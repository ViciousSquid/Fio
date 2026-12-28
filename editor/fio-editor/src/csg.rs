//! Subtract, Hollow and Room (`MainWindow.perform_subtraction`,
//! `hollow_selected_brush`, `create_room_from_brush`): boxes cut by a box
//! into up to six slabs. Each is one undo step.
//!
//! Python cuts whatever the cutter's box meets, so a trigger, a door or an
//! angled brush becomes plain axis-aligned solids. Here Subtract cuts plain
//! boxes only and leaves the others as they are, and Room, like Hollow,
//! cuts nothing but the brush it is made from. A locked brush is left too,
//! and what is cut keeps what Python drops: the first piece is the brush
//! (its UUID, its name, its wires, so those aimed at it still reach it),
//! and every piece is in its groups and hidden if it was.

use fio_geometry::kinds;
use fio_geometry::{brush::is_plain_aabb_brush, faces};
use fio_json::{Map, Value};
use fio_world::{Handle, ObjectRef};

use crate::editor::{EditorError, GROUP_KEY};
use crate::pynum::float;
use crate::Editor;

/// A room has a light for every square this wide.
const LIGHT_EVERY: f64 = 1024.0;
/// The most lights a room gets along a side; a wider one has them further
/// apart (Python goes on, to millions).
const MOST_LIGHTS: f64 = 32.0;

/// What a subtraction did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Subtracted {
    pub cut: usize,
    /// Met by the cutter, but locked or not a plain box.
    pub left: usize,
}

fn triple(rec: &Map, key: &str) -> Option<[Value; 3]> {
    match rec.get(key)?.as_array()?.as_slice() {
        [a, b, c] => Some([a.clone(), b.clone(), c.clone()]),
        _ => None,
    }
}

/// `pos -+ size / 2`.
fn extent(rec: &Map) -> Option<([f64; 3], [f64; 3])> {
    let (pos, size) = (triple(rec, "pos")?, triple(rec, "size")?);
    let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
    for k in 0..3 {
        let (p, s) = (float(&pos[k])?, float(&size[k])?);
        lo[k] = p - s / 2.0;
        hi[k] = p + s / 2.0;
    }
    Some((lo, hi))
}

fn meets(a: &([f64; 3], [f64; 3]), b: &([f64; 3], [f64; 3])) -> bool {
    (0..3).all(|k| a.0[k] < b.1[k] && a.1[k] > b.0[k])
}

/// What is left of `rec` outside the box `sub`: a slab each side, on x, then
/// y, then z, with the brush's look on every one.
fn fragments(rec: &Map, sub: &([f64; 3], [f64; 3])) -> Vec<Map> {
    const NAMES: [[&str; 2]; 3] = [["left", "right"], ["bottom", "top"], ["front", "back"]];
    let (Some((lo, hi)), Some(pos), Some(size)) = (extent(rec), triple(rec, "pos"), triple(rec, "size")) else {
        return Vec::new();
    };
    let material = faces::box_material_dicts(rec);
    let textures = material.get("textures").cloned().unwrap_or_else(|| Value::Object(Map::new()));
    let mut out = Vec::new();
    for axis in 0..3 {
        for side in 0..2 {
            let (from, to) = if side == 0 { (lo[axis], hi[axis].min(sub.0[axis])) } else { (lo[axis].max(sub.1[axis]), hi[axis]) };
            let sticks_out = if side == 0 { lo[axis] < sub.0[axis] } else { hi[axis] > sub.1[axis] };
            if !sticks_out || to - from <= 0.01 {
                continue;
            }
            // Whole on the axes still to come, and as wide as the cut on
            // those already done.
            let (mut p, mut s) = (pos.clone(), size.clone());
            let mut thin = false;
            for k in 0..axis {
                let (a, b) = (lo[k].max(sub.0[k]), hi[k].min(sub.1[k]));
                thin |= b - a <= 0.01;
                p[k] = Value::Float((a + b) / 2.0);
                s[k] = Value::Float(b - a);
            }
            if thin {
                continue;
            }
            p[axis] = Value::Float((from + to) / 2.0);
            s[axis] = Value::Float(to - from);
            let mut f = Map::new();
            f.insert("pos", Value::Array(p.to_vec()));
            f.insert("size", Value::Array(s.to_vec()));
            f.insert("operation", Value::Str("add".into()));
            f.insert("textures", textures.clone());
            if let Some(c) = rec.get("color").filter(|c| c.truthy()) {
                f.insert("color", c.clone());
            }
            if let Some(name) = rec.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
                f.insert("name", Value::Str(format!("{name}_{}", NAMES[axis][side])));
            }
            for (k, v) in material.iter() {
                if k != "textures" {
                    f.insert(k.clone(), v.clone());
                }
            }
            if rec.get("texture_tiling").is_some_and(Value::truthy) {
                f.insert("texture_tiling", Value::Bool(true));
            }
            out.push(f);
        }
    }
    out
}

impl Editor {
    /// Why a brush cannot be hollowed or made a room with walls this thick.
    pub fn hollow_refusal(&self, h: Handle, thickness: f64) -> Option<String> {
        let rec = self.world.brushes.record(h)?;
        if self.is_locked(ObjectRef::Brush(h)) {
            return Some("The brush is locked".into());
        }
        if !is_plain_aabb_brush(rec) {
            return Some("Only an axis-aligned box brush can be hollowed".into());
        }
        let least = triple(rec, "size")?.iter().filter_map(float).fold(f64::INFINITY, f64::min);
        (least <= thickness * 2.0).then(|| {
            format!("The brush is too small for walls {thickness} thick: its smallest side ({least}) must be over {}", thickness * 2.0)
        })
    }

    /// Put `pieces` where the brush `h` is. The first is that brush still:
    /// its UUID, name and connections, which wires go by. All are in its
    /// brush group and visgroups, and hidden if it was.
    fn replace_brush(&mut self, h: Handle, pieces: Vec<Map>) -> Vec<ObjectRef> {
        let Some(row) = self.world.brushes.row(h) else {
            return Vec::new();
        };
        let was = self.world.brushes.record(h).cloned().unwrap_or_default();
        self.remove_obj(ObjectRef::Brush(h));
        let mut made = Vec::with_capacity(pieces.len());
        let mut new_ids = Vec::new();
        for (i, mut rec) in pieces.into_iter().enumerate() {
            let kept: &[&str] = if i == 0 { &["name", "id", "io_connections", "_io_connections"] } else { &[] };
            if i > 0 || !was.get("id").is_some_and(Value::truthy) {
                let id = self.new_id();
                new_ids.push(id.clone());
                rec.insert("id", Value::Str(id));
            }
            for key in kept.iter().chain(&["hidden", GROUP_KEY]) {
                if let Some(v) = was.get(key).filter(|v| v.truthy()) {
                    rec.insert(*key, v.clone());
                }
            }
            made.push(ObjectRef::Brush(self.insert_brush(row + i, rec)));
        }
        let id = was.get("id").and_then(Value::as_str).unwrap_or("");
        self.join_visgroups(id, &new_ids);
        self.pieces_swapped_too(id, &new_ids);
        made
    }

    /// `new_ids` into every visgroup `id` is in.
    fn join_visgroups(&mut self, id: &str, new_ids: &[String]) {
        let Some(mut groups) = self.world.level_value("visgroups").cloned().filter(|_| !new_ids.is_empty()) else {
            return;
        };
        for g in groups.as_array_mut().into_iter().flatten() {
            let Some(ids) = g.as_object_mut().and_then(|g| g.get_mut("ids")).and_then(Value::as_array_mut) else {
                continue;
            };
            if ids.iter().any(|v| v.as_str() == Some(id)) {
                ids.extend(new_ids.iter().map(|i| Value::Str(i.clone())));
            }
        }
        self.set_level_values("Visgroups", &[("visgroups".to_string(), Some(groups))], 0);
    }

    /// Why `h` cannot be a cutter: a curve or a clip brush is never
    /// "subtract", and a map is mended of the pair as it loads.
    pub fn subtract_refusal(&self, h: Handle) -> Option<String> {
        let mut rec = self.world.brushes.record(h)?.clone();
        rec.insert("operation", Value::Str("subtract".into()));
        let mut mended = rec.clone();
        kinds::sanitise(&mut mended);
        (mended.get("operation") != rec.get("operation"))
            .then(|| "A curve or a clip brush cannot be a cutter".into())
    }

    /// The plain boxes a cutter's box meets, and how many others it does.
    fn met_by(&self, h: Handle, sub: &([f64; 3], [f64; 3])) -> (Vec<Handle>, usize) {
        let (mut cut, mut left) = (Vec::new(), 0);
        for (row, rec) in self.world.brushes.records.iter().enumerate() {
            let other = self.world.brushes.handle(row);
            if other == h
                || rec.get("operation").and_then(Value::as_str) == Some("subtract")
                || !extent(rec).is_some_and(|e| meets(&e, sub))
            {
                continue;
            }
            let special = kinds::has_behaviour(rec) || kinds::has_shader(rec);
            if special || !is_plain_aabb_brush(rec) || self.is_locked(ObjectRef::Brush(other)) {
                left += 1;
            } else {
                cut.push(other);
            }
        }
        (cut, left)
    }

    /// How many brushes a Subtract with `h` would leave as they are.
    pub fn subtract_leaves(&self, h: Handle) -> usize {
        self.world.brushes.record(h).and_then(extent).map_or(0, |sub| self.met_by(h, &sub).1)
    }

    /// `perform_subtraction`: `h` becomes a cutter and is taken out of every
    /// plain box it meets. `None`: it cannot be one
    /// ([`Editor::subtract_refusal`]).
    pub fn subtract(&mut self, h: Handle) -> Option<Subtracted> {
        if self.subtract_refusal(h).is_some() {
            return None;
        }
        let sub = extent(self.world.brushes.record(h)?)?;
        let (cut, left) = self.met_by(h, &sub);
        let done = Subtracted { cut: cut.len(), left };
        self.begin("Subtract");
        self.edit_brush(h, |r| {
            r.insert("operation", Value::Str("subtract".into()));
        });
        for other in cut {
            let pieces = fragments(self.world.brushes.record(other).expect("listed above"), &sub);
            self.replace_brush(other, pieces);
        }
        // The cutter goes to the end of the list, as Python leaves it.
        if let Some(rec) = self.world.brushes.record(h).cloned() {
            let selected = self.is_selected(ObjectRef::Brush(h));
            self.remove_obj(ObjectRef::Brush(h));
            let row = self.world.brushes.len();
            let at = ObjectRef::Brush(self.insert_brush(row, rec));
            if selected {
                self.set_selection([at]);
            }
        }
        self.commit();
        Some(done)
    }

    /// `hollow_selected_brush`: `h` becomes walls `thickness` thick, which
    /// are then the selection.
    pub fn hollow(&mut self, h: Handle, thickness: f64) -> Result<usize, String> {
        if let Some(why) = self.hollow_refusal(h, thickness) {
            return Err(why);
        }
        self.begin("Hollow");
        let walls = self.shell(h, thickness);
        self.set_selection(walls.iter().copied());
        self.commit();
        Ok(walls.len())
    }

    fn shell(&mut self, h: Handle, thickness: f64) -> Vec<ObjectRef> {
        let Some(rec) = self.world.brushes.record(h) else {
            return Vec::new();
        };
        let (Some(pos), Some(size)) = (triple(rec, "pos"), triple(rec, "size")) else {
            return Vec::new();
        };
        let mut inner = ([0.0; 3], [0.0; 3]);
        for k in 0..3 {
            let half = (float(&size[k]).unwrap_or(0.0) - thickness * 2.0) / 2.0;
            let p = float(&pos[k]).unwrap_or(0.0);
            inner.0[k] = p - half;
            inner.1[k] = p + half;
        }
        let walls = fragments(rec, &inner);
        self.replace_brush(h, walls)
    }

    /// `create_room_from_brush`: walls, and lights over the floor. How many
    /// lights.
    pub fn make_room(&mut self, h: Handle, thickness: f64) -> Result<usize, String> {
        if let Some(why) = self.hollow_refusal(h, thickness) {
            return Err(why);
        }
        let rec = self.world.brushes.record(h).ok_or("no such brush")?;
        let (Some((lo, hi)), Some(pos)) = (extent(rec), triple(rec, "pos")) else {
            return Err("The brush has no size".into());
        };
        let at = [0, 1, 2].map(|k| float(&pos[k]).unwrap_or(0.0));
        let (width, depth) = (hi[0] - lo[0] - thickness * 2.0, hi[2] - lo[2] - thickness * 2.0);
        let count = |inner: f64| (inner / LIGHT_EVERY).ceil().clamp(1.0, MOST_LIGHTS);
        let (nx, nz) = (count(width), count(depth));
        let (dx, dz) = (width / nx, depth / nz);
        let mut lights = Vec::new();
        for i in 0..nx as usize {
            for j in 0..nz as usize {
                let x = at[0] - width / 2.0 + dx / 2.0 + i as f64 * dx;
                let z = at[2] - depth / 2.0 + dz / 2.0 + j as f64 * dz;
                let light = self.new_thing_record("Light", &Value::vec3([x, at[1] + thickness, z]));
                lights.push(light.map_err(|e: EditorError| e.to_string())?);
            }
        }
        self.begin("Create room");
        self.shell(h, thickness);
        self.add_records("Create room", &[], &lights);
        self.set_selection([]);
        self.commit();
        Ok(lights.len())
    }
}
