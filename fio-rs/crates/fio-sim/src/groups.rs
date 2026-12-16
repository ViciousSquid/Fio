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
//! Not ported: `CarriedModels` (a solid model Prop in a group, or turning by
//! Rotate, whose collision proxy Python makes a mover): such a model is drawn
//! where it is carried but its collision stays where it was built
//! (`model_collision::scenery` leaves it out, as before); `_group_home` (a
//! saved game's carried entity) is not written.

use fio_geometry::brush::Solver;
use fio_geometry::placement::{authored_box, rotation_matrix};
use fio_geometry::py::py_str;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef, World};

use crate::movers::MoverTable;
use crate::writes::WriteLog;

pub const GROUP_KEY: &str = "brush_group";
pub const FOLLOWER_KEY: &str = "group_follower";

/// The keys `_follower_values` writes, in its order.
const FOLLOWER_KEYS: [&str; 9] =
    ["is_mover", "start_on", "move_once", "path_target", "distance", "speed", "rotate", "rot_axis", FOLLOWER_KEY];

fn truthy(m: &Map, k: &str) -> bool {
    m.get(k).is_some_and(Value::truthy)
}

/// `_group_name(props)`.
fn group_name(m: &Map) -> String {
    m.get(GROUP_KEY).filter(|v| v.truthy()).map(py_str).unwrap_or_default().trim().to_string()
}

/// `_is_leader(brush)`.
fn is_leader(m: &Map) -> bool {
    (truthy(m, "is_mover") || truthy(m, "is_door")) && !truthy(m, FOLLOWER_KEY)
}

/// `_follower_values(leader)`.
fn follower_values(leader: &Map) -> [Value; 9] {
    let axis = match leader.get("rot_axis").filter(|v| v.truthy()) {
        Some(Value::Array(a)) => Value::Array(a.clone()),
        _ => Value::Array(vec![Value::Float(0.0), Value::Float(1.0), Value::Float(0.0)]),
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
    let leaders: Vec<usize> = chosen.iter().copied().filter(|&r| is_leader(&recs[r])).collect();
    leaders.iter().copied().find(|&r| truthy(&recs[r], "is_door")).or(leaders.first().copied())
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
#[derive(Clone, Debug, Default)]
pub struct Groups {
    links: Vec<Link>,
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
            let Some(leader) = leader_of(world, chosen) else { continue };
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
                    links.push(Link { leader, followers: Vec::new(), seen: None, entities: Vec::new() });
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
            links[i].followers.push((fh, [home[0] - lead[0], home[1] - lead[1], home[2] - lead[2]]));
        }
        // `carried_entities(brushes, things)`.
        if !leaders_by_name.is_empty() {
            let t = &world.things;
            for row in 0..t.len() {
                let props = &t.props[row];
                let name = group_name(props);
                let Some(&(_, leader)) = leaders_by_name.iter().find(|(n, _)| *n == name) else { continue };
                if name.is_empty() || truthy(props, "parent_mover") {
                    continue;
                }
                let path = props.get("path_target").filter(|v| v.truthy()).map(py_str).unwrap_or_default();
                if &*t.kind[row] == "light" && !path.trim().is_empty() {
                    continue;
                }
                let p = t.pos[row];
                let lead = authored_box(&world.brushes.records[leader], solver);
                let i = entry(&mut links, world.brushes.handle(leader));
                links[i].entities.push((t.handle(row), [p.x - lead[0], p.y - lead[1], p.z - lead[2]]));
            }
        }
        Groups { links }
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// `LogicGroups.update()`: once a tick, after the doors, each leader
    /// that moved carries its followers and entities. `ground`: the brush
    /// the player stands on; `carry`: moves the player by a displacement.
    pub fn update(
        &mut self,
        table: &mut MoverTable,
        world: &mut World,
        writes: &mut WriteLog,
        ground: Option<Handle>,
        mut carry: impl FnMut([f64; 3]),
    ) {
        use fio_physics::MoverRuntime;
        for link in &mut self.links {
            let Some(now) = table.position_of(link.leader) else { continue };
            let spin = table.runtime(link.leader).filter(|r| r.angle != 0.0 || r.angle.is_nan());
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
                if ground == Some(f) {
                    if let Some(was) = table.position_of(f) {
                        carry([p[0] - was[0], p[1] - was[1], p[2] - was[2]]);
                    }
                }
                table.restore_placement(f, p, angle);
            }
            for &(t, offset) in &link.entities {
                let p = carried(offset);
                writes.set_thing_pos(world, t, DVec3::new(p[0], p[1], p[2]), true);
            }
        }
    }
}
