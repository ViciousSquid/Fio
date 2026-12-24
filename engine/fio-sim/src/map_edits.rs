//! The map changed under a running session: what the console's `delete`,
//! `portal_delete`, `connect` and `disconnect` do in Play (Python changes
//! `editor_state` and calls `LogicWorld.build_entity_caches`).
//!
//! The change is the session's. An object taken away is out of the world in
//! every sense: its UUID and name find nothing, its wires fire nothing, its
//! collision, body, mover row and brain are gone. What was authored is kept
//! aside with its row, and Stop puts it back there with its UUID, its wires
//! and the values the map gave it.

use std::collections::HashSet;

use fio_json::{Map, Value};
use fio_logic::OutputConnection;
use fio_physics::grid::scenery_index;
use fio_world::{Handle, ObjectRef, World};

use crate::session::PlaySession;
use crate::writes::WriteLog;

/// An authored object taken out of the world.
#[derive(Clone, Debug)]
struct Removed {
    brush: bool,
    /// The row it had as it went.
    row: usize,
    record: Map,
}

/// What the session changed of the map's objects and wires.
#[derive(Clone, Debug, Default)]
pub struct MapEdits {
    removed: Vec<Removed>,
    /// The entities wired anew, with the connections the map gave them (a
    /// brush's are in its record: the write log has those).
    rewired: Vec<(Handle, Vec<Value>)>,
    /// What the console added (session things, all of them).
    pub(crate) made: Vec<Handle>,
}

/// What a Stop that keeps play's changes leaves for the editor to do.
#[derive(Clone, Debug, Default)]
pub struct Kept {
    /// Objects the console deleted (they are in the world again).
    pub removed: Vec<ObjectRef>,
    /// The records of the things it added (they are not in it).
    pub made: Vec<Map>,
}

impl MapEdits {
    /// The UUIDs of the things (`brushes`: of the brushes) taken out.
    pub(crate) fn removed_ids(&self, brushes: bool) -> impl Iterator<Item = &str> {
        self.removed
            .iter()
            .filter(move |r| r.brush == brushes)
            .filter_map(Removed::id)
    }

    /// The records of the things the console added that still are.
    pub(crate) fn made_records(&self, world: &World) -> Vec<Map> {
        let rows = self.made.iter().filter_map(|&h| world.things.row(h));
        rows.map(|r| world.thing_record(r)).collect()
    }

    /// Stop, once the write log is back and the session's own things are
    /// out: the wires (unless `keep`), then the objects, last taken first,
    /// each in its row. Those objects.
    pub(crate) fn undo(&mut self, world: &mut World, keep: bool) -> Vec<ObjectRef> {
        for (h, io) in self.rewired.drain(..) {
            if !keep {
                world.set_thing_io(h, io);
            }
        }
        let back = self.removed.drain(..).rev().map(|r| {
            if r.brush {
                ObjectRef::Brush(world.insert_brush_at(r.row, r.record))
            } else {
                ObjectRef::Thing(world.insert_thing_record_at(r.row, &r.record))
            }
        });
        back.collect()
    }
}

impl Removed {
    fn id(&self) -> Option<&str> {
        let of = if self.brush {
            Some(&self.record)
        } else {
            self.record.get("properties").and_then(Value::as_object)
        };
        of?.get("id")?.as_str()
    }
}

/// `o`'s record as the map has it, whatever the session wrote.
fn authored_record(
    world: &World,
    log: &WriteLog,
    o: ObjectRef,
    io: Option<Vec<Value>>,
) -> Option<Map> {
    let props = log.authored(world, o)?;
    match o {
        ObjectRef::Brush(_) => Some(props),
        ObjectRef::Thing(h) => {
            let pos = log.authored_pos(world, h)?;
            let mut rec = world.thing_record_with(world.things.row(h)?, pos, props);
            if let Some(io) = io {
                rec.insert("io_connections", Value::Array(io));
            }
            Some(rec)
        }
    }
}

impl PlaySession {
    /// `_remove_entities(entities)`: those that still are in the world go,
    /// for the rest of this Play. How many went.
    pub fn remove_objects(&mut self, world: &mut World, objects: &[ObjectRef]) -> usize {
        self.write_log.flush(world);
        self.whole_world(world);
        let mut gone: HashSet<ObjectRef> = HashSet::new();
        for &o in objects {
            let row = match o {
                ObjectRef::Brush(h) => world.brushes.row(h),
                ObjectRef::Thing(h) => world.things.row(h),
            };
            let Some(row) = row else { continue };
            let state = &self.gameplay.state;
            let own = matches!(o, ObjectRef::Thing(h) if state.session_things.contains(&h));
            if !own {
                let rewired = &mut self.map_edits.rewired;
                let at = rewired.iter().position(|(t, _)| ObjectRef::Thing(*t) == o);
                let io = at.map(|i| rewired.remove(i).1);
                let Some(record) = authored_record(world, &self.write_log, o, io) else {
                    continue;
                };
                let brush = matches!(o, ObjectRef::Brush(_));
                self.map_edits.removed.push(Removed { brush, row, record });
            }
            match o {
                ObjectRef::Brush(h) => {
                    self.props.remove_brush(h);
                    world.remove_brush(h);
                }
                ObjectRef::Thing(h) => {
                    self.props.remove_thing(h);
                    world.remove_thing(h);
                }
            }
            gone.insert(o);
        }
        if !gone.is_empty() {
            self.after_removal(world, &gone);
        }
        gone.len()
    }

    /// Everything the session holds of `gone` let go of.
    fn after_removal(&mut self, world: &mut World, gone: &HashSet<ObjectRef>) {
        let is_gone = |h: Handle| gone.contains(&ObjectRef::Thing(h));
        for p in self.players.iter_mut() {
            if p.hands.held.is_some_and(|o| gone.contains(&o)) {
                self.pickups.forget_held(&mut p.hands);
            }
        }
        let state = &mut self.gameplay.state;
        state.session_things.retain(|&h| !is_gone(h));
        state.things_touched = true;
        let brushes: HashSet<Handle> = gone
            .iter()
            .filter_map(|o| match o {
                ObjectRef::Brush(h) => Some(*h),
                ObjectRef::Thing(_) => None,
            })
            .collect();
        if !brushes.is_empty() {
            state.movers.forget(&brushes);
            state.collision_dirty = true;
        }
        // The scenery models' collision and the solid curves'.
        let proxies: HashSet<Handle> = (0..self.scenery.len())
            .filter(|&i| is_gone(self.scenery[i]))
            .map(fio_physics::grid::scenery_handle)
            .collect();
        if !proxies.is_empty() {
            let mut boxes = self.grid.swap_scenery(Vec::new());
            boxes.retain(|c| !proxies.contains(&c.handle));
            self.grid.swap_scenery(boxes);
        }
        if let Some(a) = self.approach.as_mut() {
            a.forget(|i| self.scenery.get(i).is_some_and(|&h| is_gone(h)));
        }
        let is_curve = |p: &fio_physics::MeshProxy| scenery_index(p.source).is_none();
        let had = self.meshes.proxies.iter().filter(|p| is_curve(p)).count();
        self.meshes
            .proxies
            .retain(|p| !proxies.contains(&p.source) && !brushes.contains(&p.source));
        let curves: Vec<_> = self
            .meshes
            .proxies
            .iter()
            .filter(|p| is_curve(p))
            .cloned()
            .collect();
        let left = curves.len();
        self.gameplay
            .state
            .groups
            .models
            .forget(is_gone, &self.meshes.proxies, 0);
        self.forget_models_off(&proxies, left, is_gone);
        if left != had {
            let cell_size = self.meshes.cell_size;
            let curves = fio_physics::MeshWorld {
                proxies: curves,
                cell_size,
                ..Default::default()
            };
            self.grid.set_curves(Some(std::sync::Arc::new(
                fio_physics::rigid::curves::CurveRows::from_meshes(&curves),
            )));
        }
        self.explosions.things_removed();
        // `build_entity_caches()`.
        self.index.rebuild(world);
        self.grid
            .populate(world, &self.gameplay.state.movers, &self.solver);
        // What stood on it falls.
        let field = Some(&self.gameplay.state.gravity);
        self.props.soma.wake_floating(&self.grid, field, None);
    }

    /// `set_connections(entity, connections)` in Play: `o`'s wires are `io`
    /// until Stop. The wires that stay keep whether they have fired.
    pub fn rewire(&mut self, world: &mut World, o: ObjectRef, io: Vec<Value>) {
        self.write_log.flush(world);
        let e = self.index.ref_of(o);
        self.index.refresh_connections(world, e);
        let was: Vec<(Value, OutputConnection)> = self.index.wires(e);
        match o {
            ObjectRef::Thing(h) => {
                let Some(row) = world.things.row(h) else {
                    return;
                };
                let own = self.gameplay.state.session_things.contains(&h);
                let rewired = &mut self.map_edits.rewired;
                if !own && !rewired.iter().any(|(t, _)| *t == h) {
                    rewired.push((h, world.things.io[row].clone()));
                }
                world.set_thing_io(h, io);
            }
            ObjectRef::Brush(_) => {
                let keys = ["io_connections", "_io_connections"];
                self.write_log.write_keys(world, o, &keys, false, move |r| {
                    r.remove("_io_connections");
                    r.insert("io_connections", Value::Array(io));
                });
            }
        }
        self.index.refresh_connections(world, e);
        self.index.keep_fired(e, was);
        // Who counts a gate's incoming wires counts them again.
        *self.gameplay.state.target_index.borrow_mut() = None;
    }
}
