//! LogicSwap in the editor (Rust only): "Swap these...", what its targets
//! have now that can be swapped, and copies of one, which swap the copies
//! made beside them.

use std::collections::HashMap;

use fio_json::{Map, Value};
use fio_logic::groups::visgroups_from_json;
use fio_logic::pystr::py_str;
use fio_logic::swap::{Swap, What, CABLES, SWAP};
use fio_world::{Kind, ObjectRef, World};

use crate::editor::Editor;

/// What the targets of a LogicSwap have that a row can replace, what most of
/// them have first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uses {
    pub models: Vec<String>,
    pub textures: Vec<String>,
    /// Words of [`CABLES`].
    pub cables: Vec<String>,
}

impl Uses {
    /// The first row for them, and what it replaces.
    fn first(&self) -> (What, &str) {
        let all = [
            (What::Model, &self.models),
            (What::Cable, &self.cables),
            (What::Texture, &self.textures),
        ];
        let mut first = all
            .iter()
            .filter_map(|(w, a)| Some((*w, a.first()?.as_str())));
        first.next().unwrap_or((What::Texture, ""))
    }
}

fn props(world: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => world.brushes.record(h),
        ObjectRef::Thing(h) => world.things.row(h).map(|r| &world.things.props[r]),
    }
}

fn kind(world: &World, o: ObjectRef) -> Option<Kind> {
    match o {
        ObjectRef::Brush(_) => None,
        ObjectRef::Thing(h) => world.things.row(h).map(|r| world.things.kinds[r]),
    }
}

/// The objects that `targets` are, a visgroup's members for the visgroup.
fn objects(world: &World, targets: &[String]) -> Vec<ObjectRef> {
    let groups = world.level_value("visgroups").map(visgroups_from_json);
    let groups = groups.unwrap_or_default();
    let mut out = Vec::new();
    for id in targets {
        let group = groups.iter().find(|g| g.id == *id);
        let ids = group.map_or(std::slice::from_ref(id), |g| &g.ids[..]);
        out.extend(ids.iter().filter_map(|id| world.lookup_id(id)));
    }
    out
}

/// What `targets`, UUIDs of objects and visgroups, have now.
pub fn uses(world: &World, targets: &[String]) -> Uses {
    let mut counts: [HashMap<String, usize>; 3] = Default::default();
    let mut add = |of: usize, name: &str| {
        let name = name.trim();
        if !name.is_empty() && !name.starts_with("tools/") {
            *counts[of].entry(name.to_string()).or_default() += 1;
        }
    };
    for o in objects(world, targets) {
        let Some(p) = props(world, o) else { continue };
        let text = |key: &str| p.get(key).and_then(Value::as_str).unwrap_or("");
        match kind(world, o) {
            None => {
                for t in fio_geometry::faces::face_textures(p) {
                    add(1, &t);
                }
            }
            Some(Kind::Prop | Kind::PropPhysics) => {
                add(0, text("model_path"));
                add(1, text("texture"));
            }
            Some(Kind::Decal) => add(1, text("texture")),
            Some(Kind::PathNode) => {
                add(1, text("cable_texture"));
                let look = text("cable_look").to_lowercase();
                let second =
                    |key: &str, word: &str| usize::from(text(key).eq_ignore_ascii_case(word));
                let at = match look.as_str() {
                    "bunting" => 1 + second("cable_bunting", "vintage"),
                    "festoon" if second("cable_festoon", "one") == 1 => 5,
                    "festoon" => 3 + second("cable_festoon", "coloured"),
                    _ => 0,
                };
                add(2, CABLES[at].0);
            }
            _ => {}
        }
    }
    let [models, textures, cables] = counts.map(|c| {
        let mut all: Vec<_> = c.into_iter().collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        all.into_iter().map(|(name, _)| name).collect()
    });
    Uses {
        models,
        textures,
        cables,
    }
}

/// A look as the editor makes one.
pub fn new_look(name: &str, rows: Vec<Value>) -> Value {
    let mut look = Map::new();
    look.insert("name", Value::Str(name.into()));
    look.insert("chance", Value::Int(1));
    look.insert("when", Value::Str(String::new()));
    look.insert("rows", Value::Array(rows));
    Value::Object(look)
}

/// A row of a look: `from` empty is anything.
pub fn new_row(what: What, from: &str) -> Value {
    let mut row = Map::new();
    row.insert("what", Value::Str(what.word().into()));
    row.insert("from", Value::Str(from.into()));
    row.insert("to", Value::Str(String::new()));
    Value::Object(row)
}

impl Editor {
    /// Those of `objects` that a LogicSwap can change.
    pub fn swappable(&self, objects: &[ObjectRef]) -> Vec<ObjectRef> {
        let can = |o: &&ObjectRef| match **o {
            ObjectRef::Brush(h) => self.world.brushes.row(h).is_some(),
            ObjectRef::Thing(_) => matches!(
                kind(&self.world, **o),
                Some(Kind::Prop | Kind::PropPhysics | Kind::Decal | Kind::PathNode)
            ),
        };
        objects.iter().filter(can).copied().collect()
    }

    fn uuids(&self, objects: &[ObjectRef]) -> Vec<String> {
        let id = |o: &ObjectRef| props(&self.world, *o)?.get("id").map(py_str);
        objects.iter().filter_map(id).collect()
    }

    /// The LogicSwap among `objects`, if there is one alone.
    pub fn swap_among(&self, objects: &[ObjectRef]) -> Option<ObjectRef> {
        let is = |o: &&ObjectRef| kind(&self.world, **o) == Some(Kind::LogicSwap);
        let mut all = objects.iter().filter(is);
        let one = all.next().copied();
        one.filter(|_| all.next().is_none())
    }

    /// "Swap these...": a LogicSwap that has `objects` as its targets, and a
    /// look for what they are now beside an empty one, selected; or, with
    /// one among them, they are added to its targets. One step.
    pub fn swap_these(&mut self, objects: &[ObjectRef]) -> Option<ObjectRef> {
        let targets = self.swappable(objects);
        if targets.is_empty() {
            return None;
        }
        let ids = self.uuids(&targets);
        if let Some(swap) = self.swap_among(objects) {
            self.begin("Swap These");
            self.add_swap_targets(swap, &ids);
            self.set_selection([swap]);
            self.commit();
            return Some(swap);
        }
        let places: Vec<[f64; 3]> = targets
            .iter()
            .filter_map(|o| self.position_of(*o))
            .collect();
        let n = places.len().max(1) as f64;
        let middle: [f64; 3] =
            std::array::from_fn(|k| (places.iter().map(|p| p[k]).sum::<f64>() / n).round());
        let pos = Value::Array(middle.iter().map(|v| Value::Float(*v)).collect());
        let mut rec = self.new_thing_record("LogicSwap", &pos).ok()?;
        let p = rec.get_mut("properties")?.as_object_mut()?;
        let uses = uses(&self.world, &ids);
        let (what, from) = uses.first();
        let looks = vec![
            new_look("As made", Vec::new()),
            new_look("Look 2", vec![new_row(what, from)]),
        ];
        p.insert("targets", strings(&ids));
        p.insert("looks", Value::Array(looks));
        self.begin("Swap These");
        let made = self.add_records("Swap These", &[], &[rec]);
        self.set_selection(made.iter().copied());
        self.commit();
        made.first().copied()
    }

    /// `ids` too are targets of the LogicSwap `swap`.
    fn add_swap_targets(&mut self, swap: ObjectRef, ids: &[String]) {
        let ObjectRef::Thing(h) = swap else { return };
        self.edit_thing(h, |rec| {
            let p = rec.get_mut("properties").and_then(Value::as_object_mut);
            let Some(p) = p else { return };
            let mut all = Swap::of(p).targets;
            for id in ids {
                if !all.contains(id) {
                    all.push(id.clone());
                }
            }
            p.insert("targets", strings(&all));
        });
    }

    /// Fresh copies, each `(the UUID it was copied from, the copy)`: a
    /// LogicSwap among them has the copies made beside it as targets, not
    /// what they were copied from. Part of the caller's step.
    pub(crate) fn swaps_of_copies(&mut self, copies: &[(String, ObjectRef)]) {
        let swap = |o: &ObjectRef| kind(&self.world, *o) == Some(Kind::LogicSwap);
        let swaps: Vec<ObjectRef> = copies.iter().map(|c| c.1).filter(swap).collect();
        if swaps.is_empty() {
            return;
        }
        let new: HashMap<&str, String> = copies
            .iter()
            .filter_map(|(old, o)| {
                Some((old.as_str(), props(&self.world, *o)?.get("id").map(py_str)?))
            })
            .collect();
        for swap in swaps {
            let ObjectRef::Thing(h) = swap else { continue };
            self.edit_thing(h, |rec| {
                let p = rec.get_mut("properties").and_then(Value::as_object_mut);
                let Some(p) = p else { return };
                fio_world::ids::in_swap(p, &mut |id| {
                    if let Some(new) = new.get(id.as_str()) {
                        id.clone_from(new);
                    }
                });
            });
        }
    }

    /// The pieces `new_ids` that `id` was cut into are targets where it is.
    pub(crate) fn pieces_swapped_too(&mut self, id: &str, new_ids: &[String]) {
        if id.is_empty() || new_ids.is_empty() {
            return;
        }
        let w = &self.world;
        let has = |r: &usize| {
            let p = &w.things.props[*r];
            p.get("type").and_then(Value::as_str) == Some(SWAP)
                && Swap::of(p).targets.iter().any(|t| t == id)
        };
        let rows = w.things.of_kind(Kind::LogicSwap).filter(has);
        let swaps: Vec<ObjectRef> = rows.map(|r| ObjectRef::Thing(w.things.handle(r))).collect();
        for swap in swaps {
            self.add_swap_targets(swap, new_ids);
        }
    }
}

fn strings(ids: &[String]) -> Value {
    Value::Array(ids.iter().map(|i| Value::Str(i.clone())).collect())
}
