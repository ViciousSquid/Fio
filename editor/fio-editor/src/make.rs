//! What a 2D view's right-click makes of brushes and the ground under the
//! cursor: a light volume, gravity volumes or sections of brushes, a linked
//! pair of portals; what a box drawn round things selects; and the wheel over a
//! light (`View2D.contextMenuEvent`, `wheelEvent`). Each is one undo step.

use fio_geometry::brush::Solve;
use fio_geometry::kinds::{self, Kind};
use fio_geometry::placement::world_box;
use fio_json::{Map, Value};
use fio_world::{Handle, ObjectRef};

use crate::editor::EditorError;
use crate::pynum::float;
use crate::{placement, Editor, ViewKind};

/// The runs of the wheel over a light (`Editor::burst`): a turn of it on
/// one light is one step.
const RUN_RADIUS: u64 = 0x4c52_0000_0000_0000;
const RUN_INTENSITY: u64 = 0x4c49_0000_0000_0000;

/// A kind of volume brushes are made, and made plain again.
struct Volume {
    kind: Kind<'static>,
    is: fn(&Map) -> bool,
    unmake: fn(&mut Map),
    /// The undo step's.
    label: &'static str,
    word: &'static str,
    words: &'static str,
}

const GRAVITY: Volume = Volume {
    kind: Kind::Gravity,
    is: kinds::is_gravity_volume,
    unmake: kinds::unmake_gravity_volume,
    label: "Convert To Gravity Volume",
    word: "gravity volume",
    words: "gravity volumes",
};

const SECTION: Volume = Volume {
    kind: Kind::Section,
    is: kinds::is_section,
    unmake: kinds::unmake_section,
    label: "Convert To Section",
    word: "section",
    words: "sections",
};

impl Editor {
    /// `create_light_volume_from_brush(brush)`: the brush replaced by a
    /// light volume filling its box, its light source at the centre.
    pub fn light_volume_from_brush(&mut self, h: Handle) -> Result<String, String> {
        let Some(rec) = self.world.brushes.record(h) else {
            return Ok(String::new());
        };
        if self.is_locked(ObjectRef::Brush(h)) {
            return Err("Cannot replace a locked brush".into());
        }
        let b = world_box(rec, &Solve, None);
        let (lo, hi): ([f64; 3], [f64; 3]) = (
            std::array::from_fn(|k| b[k] - b[k + 3]),
            std::array::from_fn(|k| b[k] + b[k + 3]),
        );
        let mut props = Map::new();
        props.insert(
            "volume_size",
            Value::vec3(std::array::from_fn(|k| (hi[k] - lo[k]).abs().max(8.0))),
        );
        props.insert("source_offset", Value::vec3([0.0; 3]));
        let pos = Value::vec3(std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0));
        let made = self
            .registry
            .construct("LightVolume", Some(&pos), Some(props), &mut self.cx)
            .map_err(|e| format!("LightVolume: {e}"))?;
        let Value::Object(rec) = made.to_dict() else {
            return Ok(String::new());
        };
        self.begin("Light Volume");
        self.remove_obj(ObjectRef::Brush(h));
        let row = self.world.things.len();
        let t = self.insert_thing(row, rec);
        self.set_selection([ObjectRef::Thing(t)]);
        self.commit();
        Ok("Light Volume created from the brush".into())
    }

    /// `set_brush_gravity_volume(brushes)`: the brushes made gravity
    /// volumes, or plain again when every one is one already.
    pub fn toggle_gravity_volumes(&mut self, brushes: &[Handle]) -> Result<String, String> {
        let make = |ed: &mut Editor, h: Handle| {
            ed.edit_brush(h, kinds::make_gravity_volume);
        };
        self.toggle_volumes(brushes, &GRAVITY, make)
    }

    /// The brushes made sections, each with a name of its own if it had
    /// none, or plain again when every one is a section already.
    pub fn toggle_sections(&mut self, brushes: &[Handle]) -> Result<String, String> {
        let make = |ed: &mut Editor, h: Handle| {
            let named = |r: &Map| r.get("name").is_some_and(Value::truthy);
            let name = match ed.world.brushes.record(h).is_some_and(named) {
                true => None,
                false => Some(ed.free_section_name()),
            };
            ed.edit_brush(h, |rec| {
                kinds::make_section(rec);
                if let Some(name) = name {
                    rec.insert("name", Value::Str(name));
                }
            });
        };
        self.toggle_volumes(brushes, &SECTION, make)
    }

    /// "Section 1", or the first number after it no object is called by.
    pub fn free_section_name(&self) -> String {
        (1..)
            .map(|n| format!("Section {n}"))
            .find(|n| !self.name_taken(n))
            .unwrap()
    }

    /// The brushes made the volume `v` names by `make`, or plain again when
    /// every one is one already: one undo step.
    fn toggle_volumes(
        &mut self,
        brushes: &[Handle],
        v: &Volume,
        mut to_volume: impl FnMut(&mut Editor, Handle),
    ) -> Result<String, String> {
        let live: Vec<Handle> = brushes
            .iter()
            .copied()
            .filter(|&h| self.world.brushes.row(h).is_some())
            .collect();
        let is = |ed: &Editor, h: Handle| ed.world.brushes.record(h).is_some_and(v.is);
        let make = !live.iter().all(|&h| is(self, h));
        let targets: Vec<Handle> = live
            .iter()
            .copied()
            .filter(|&h| is(self, h) != make)
            .collect();
        if targets.is_empty() {
            return Ok(String::new());
        }
        if targets.iter().any(|&h| self.is_locked(ObjectRef::Brush(h))) {
            return Err("Cannot convert a locked brush".into());
        }
        if make {
            for &h in &targets {
                if let Some(why) = self
                    .world
                    .brushes
                    .record(h)
                    .and_then(|r| kinds::refusal(r, v.kind))
                {
                    return Err(why.into());
                }
            }
        }
        self.begin(if make {
            v.label
        } else {
            "Convert back to brush"
        });
        for &h in &targets {
            if make {
                to_volume(self, h);
            } else {
                self.edit_brush(h, v.unmake);
            }
        }
        self.set_selection(live.into_iter().map(ObjectRef::Brush));
        self.commit();
        let Volume { word, words, .. } = v;
        let capital = word[..1].to_uppercase() + &word[1..];
        Ok(match (make, targets.len()) {
            (true, 1) => format!("Brush made a {word}"),
            (true, n) => format!("{n} brushes made {words}"),
            (false, 1) => format!("{capital} made a plain brush again"),
            (false, n) => format!("{n} {words} made plain brushes again"),
        })
    }

    /// `select_brushes_inside(container)`: what lies within the box as the
    /// view shows it is selected, and the box goes.
    pub fn select_inside(&mut self, container: Handle, view: ViewKind) -> Result<String, String> {
        let ends = |rec: &Map, k: usize| {
            let at = |key: &str| {
                rec.get(key)
                    .and_then(Value::as_array)
                    .and_then(|a| a.get(k))
                    .and_then(float)
            };
            let (p, s) = (at("pos").unwrap_or(0.0), at("size").unwrap_or(0.0));
            (p - s / 2.0, p + s / 2.0)
        };
        let (i1, i2) = view.axes();
        let Some(rec) = self.world.brushes.record(container) else {
            return Ok(String::new());
        };
        let (c1, c2) = (ends(rec, i1), ends(rec, i2));
        let within = |a: (f64, f64), c: (f64, f64)| a.0 >= c.0 && a.1 <= c.1;
        let mut found = Vec::new();
        for (r, rec) in self.world.brushes.records.iter().enumerate() {
            let h = self.world.brushes.handle(r);
            let hidden = self.world.brushes.hidden_itself(r)
                || self.view_hidden.contains(&ObjectRef::Brush(h));
            if h != container && !hidden && within(ends(rec, i1), c1) && within(ends(rec, i2), c2) {
                found.push(ObjectRef::Brush(h));
            }
        }
        for (r, p) in self.world.things.pos.iter().enumerate() {
            let o = ObjectRef::Thing(self.world.things.handle(r));
            let hidden = self.world.things.hidden_itself(r) || self.view_hidden.contains(&o);
            if !hidden && within((p[i1], p[i1]), c1) && within((p[i2], p[i2]), c2) {
                found.push(o);
            }
        }
        self.begin("Select Inside");
        self.remove_obj(ObjectRef::Brush(container));
        let n = found.len();
        self.set_selection(found);
        self.commit();
        if n == 0 {
            return Err("No objects inside box".into());
        }
        Ok(format!("Selected {n} object(s) inside box"))
    }

    /// Portal > Portal Pair (linked): two portals facing each other 256
    /// units apart along X, each the other's target. (Python takes its undo
    /// step with the second one already in the map, which undo then left
    /// there; here undo takes both away.)
    pub fn place_portal_pair(
        &mut self,
        view: ViewKind,
        at: [f64; 2],
    ) -> Result<Handle, EditorError> {
        let (i1, i2) = view.axes();
        let mut pos = [Value::Int(0), Value::Int(40), Value::Int(0)];
        (pos[i1], pos[i2]) = (Value::Float(at[0]), Value::Float(at[1]));
        let mut far = pos.clone();
        far[0] = crate::pynum::add(&far[0], &Value::Int(256));
        let mut pair = Vec::new();
        for (pos, turn) in [(pos, 0.0), (far, 180.0)] {
            let pos = Value::Array(pos.to_vec());
            let mut t = self
                .registry
                .construct("Portal", Some(&pos), None, &mut self.cx)
                .map_err(|e| EditorError::Entity(format!("Portal: {e}")))?;
            t.set_property("rotation", Value::vec3([turn, 0.0, 0.0]));
            t.set_property("angle", Value::Float(turn));
            pair.push(t);
        }
        // Each keeps the name it was made with.
        let mut names: Vec<String> = Vec::new();
        for t in &mut pair {
            let held = t
                .properties
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .map(str::to_string);
            let name = held.unwrap_or_else(|| {
                let n = (1..)
                    .map(|n| format!("portal_{n}"))
                    .find(|n| !self.name_taken(n) && !names.contains(n))
                    .unwrap();
                t.set_property("name", Value::Str(n.clone()));
                n
            });
            names.push(name);
        }
        let mut recs = Vec::new();
        for (mut t, target) in pair.into_iter().zip(names.into_iter().rev()) {
            t.set_property("portal_target", Value::Str(target));
            let Value::Object(mut rec) = t.to_dict() else {
                return Err(EditorError::Entity("to_dict".into()));
            };
            self.place_record_clear(&mut rec, view);
            recs.push(rec);
        }
        self.begin("Add Portal Pair");
        let row = self.world.things.len();
        // The second goes in first, as in Python.
        self.insert_thing(row, recs.pop().unwrap());
        let h = self.insert_thing(row + 1, recs.pop().unwrap());
        self.set_selection([ObjectRef::Thing(h)]);
        self.commit();
        Ok(h)
    }

    /// `place_clear_of_solid(thing)`: out of any solid brush it would sit
    /// in, the shortest way.
    pub(crate) fn place_record_clear(&self, rec: &mut Map, view: ViewKind) {
        let Some(p) = rec
            .get("pos")
            .and_then(Value::as_array)
            .filter(|a| a.len() >= 3)
        else {
            return;
        };
        let p3 = std::array::from_fn(|k| float(&p[k]).unwrap_or(0.0));
        let empty = Map::new();
        let half = placement::thing_half_extents(
            rec.get("properties")
                .and_then(Value::as_object)
                .unwrap_or(&empty),
        );
        if let Some(to) = placement::place_clear(
            p3,
            half,
            &self.world.brushes.records,
            Some(view.depth_axis()),
        ) {
            rec.insert("pos", Value::vec3(to));
        }
    }

    /// The selected light the wheel changes: the primary, a Light.
    pub fn wheel_light(&self) -> Option<Handle> {
        match self.primary() {
            Some(ObjectRef::Thing(h))
                if self
                    .world
                    .things
                    .row(h)
                    .is_some_and(|r| &*self.world.things.kind[r] == "light") =>
            {
                Some(h)
            }
            _ => None,
        }
    }

    /// Shift+wheel: the light's radius by 32; Ctrl+wheel (`intensity`): its
    /// intensity by 0.1. A run of them on one light is one undo step (Python
    /// takes none).
    pub fn light_wheel(&mut self, up: bool, intensity: bool) -> Option<String> {
        let h = self.wheel_light()?;
        let r = self.world.things.row(h)?;
        let id = self.world.things.ids[r]
            .bytes()
            .fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64))
            >> 16;
        let get = |k: &str, d: f64| {
            self.world.things.props[r]
                .get(k)
                .and_then(float)
                .unwrap_or(d)
        };
        let (key, v, run, label, said) = if intensity {
            let v = get("intensity", 1.0);
            let v = if up {
                (v + 0.1).min(10.0)
            } else {
                (v - 0.1).max(0.1)
            };
            let v = fio_geometry::py::py_round(v, 2);
            (
                "intensity",
                v,
                RUN_INTENSITY ^ id,
                "Light intensity",
                format!("Light intensity: {v:.2}"),
            )
        } else {
            let v = get("radius", 512.0);
            let v = if up { v + 32.0 } else { (v - 32.0).max(32.0) };
            (
                "radius",
                v,
                RUN_RADIUS ^ id,
                "Light radius",
                format!("Light radius: {v:.0}"),
            )
        };
        self.burst(run, label, |ed| {
            ed.edit_fields(ObjectRef::Thing(h), |p| {
                p.insert(key, Value::Float(v));
            })
        });
        Some(said)
    }
}
