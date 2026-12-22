//! The 3D view's editing aids (`engine/renderer/core/overlays.py`): the
//! floor grid, the selected brushes' outlines, a trigger's collision box,
//! the portals' outlines, the light volumes and the links between objects,
//! as lines for passes/aids.rs. None in Play. GPU-free; made again only
//! when something it shows changed.

use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

use crate::view_marks::{box_edges, Line3, ViewMarks};

/// `view.world_size`: the floor grid reaches this far each way.
pub const WORLD_SIZE: f32 = 2048.0;

#[derive(Default)]
pub struct Aids {
    /// Lines the scene hides, then lines over everything.
    pub hidden: Vec<Line3>,
    pub over: Vec<Line3>,
    /// The floor grid's spacing (0: none).
    pub grid: f32,
    /// Moves when a line changes, and when the grid does.
    pub lines_version: u64,
    pub version: u64,
    seen: Option<Key>,
}

#[derive(Clone, PartialEq)]
struct Key {
    playing: bool,
    links: bool,
    lines: u64,
    selection: Vec<ObjectRef>,
    /// `Scene::objects_version`, while a brush is selected.
    objects: u64,
}

/// What the aids are made from this frame.
pub struct Want<'a> {
    pub playing: bool,
    pub links: bool,
    /// The grid's spacing while it is shown.
    pub grid: Option<i64>,
    pub selection: &'a [ObjectRef],
    pub objects_version: u64,
}

fn flag(p: &Map, k: &str) -> bool {
    p.get(k).is_some_and(Value::truthy)
}

/// A brush's edges: its convex shape's, else its box's
/// (`draw_selected_brush_outline`).
pub fn brush_edges(rec: &Map) -> Vec<([f32; 3], [f32; 3])> {
    use fio_geometry::brush::{brush_has_geometry, get_shape, is_curve, Solve};
    if brush_has_geometry(rec) && !is_curve(rec) {
        if let Some(s) = get_shape(rec, &Solve).filter(|s| s.is_valid()) {
            let v = s.verts();
            let at = |i: u32| {
                let p = v[i as usize];
                [p.x as f32, p.y as f32, p.z as f32]
            };
            return s.edges().iter().map(|&(a, b)| (at(a), at(b))).collect();
        }
    }
    let (c, half) = box_of(rec);
    box_edges(c, half)
}

fn box_of(rec: &Map) -> ([f32; 3], [f32; 3]) {
    let (lo, hi) = fio_editor::pick::brush_bounds(rec);
    (std::array::from_fn(|i| ((lo[i] + hi[i]) / 2.0) as f32), std::array::from_fn(|i| ((hi[i] - lo[i]) / 2.0) as f32))
}

impl Aids {
    /// Bring the lines up to date; whether anything changed.
    pub fn sync(&mut self, world: &World, marks: &ViewMarks, w: &Want<'_>) -> bool {
        let grid = w.grid.filter(|_| !w.playing).map_or(0.0, |g| g.max(1) as f32);
        let brushes: Vec<ObjectRef> = w.selection.iter().filter(|o| matches!(o, ObjectRef::Brush(_))).copied().collect();
        let key = Key {
            playing: w.playing,
            links: w.links,
            lines: if w.playing { 0 } else { marks.lines_version },
            objects: if brushes.is_empty() || w.playing { 0 } else { w.objects_version },
            selection: brushes,
        };
        let changed = self.seen.as_ref() != Some(&key);
        if !changed && grid == self.grid {
            return false;
        }
        self.version += 1;
        self.grid = grid;
        if !changed {
            return true;
        }
        self.lines_version += 1;
        self.hidden.clear();
        self.over.clear();
        if !w.playing {
            (self.hidden, self.over) = marks.lines();
            if w.links {
                self.hidden.extend(marks.link_lines());
            }
            for o in &key.selection {
                let ObjectRef::Brush(h) = o else { continue };
                let Some(rec) = world.brushes.record(*h) else { continue };
                let yellow = Line3 { width: 2.0, colour: [1.0, 1.0, 0.0, 1.0], ..Line3::default() };
                self.over.extend(brush_edges(rec).into_iter().map(|(a, b)| Line3 { a, b, ..yellow }));
                // `draw_aabb_bounds`: a selected trigger's Show AABB bounds.
                if flag(rec, "is_trigger") && flag(rec, "show_aabb_bounds") {
                    let (c, half) = box_of(rec);
                    let orange = Line3 { width: 1.5, colour: [1.0, 140.0 / 255.0, 0.0, 1.0], dash: [8.0, 5.0], ..Line3::default() };
                    self.over.extend(box_edges(c, half).into_iter().map(|(a, b)| Line3 { a, b, ..orange }));
                }
            }
        }
        self.seen = Some(key);
        true
    }
}
