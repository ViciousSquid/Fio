//! The 3D view's editing aids (`engine/renderer/core/overlays.py`): the
//! floor grid, the selected brushes' outlines, a trigger's collision box,
//! the portals' outlines, the light volumes and the links between objects,
//! as lines for passes/aids.rs. None in Play. GPU-free; made again only
//! when something it shows changed.

use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

use crate::view_marks::{box_edges, Line3, ViewMarks};

#[derive(Default)]
pub struct Aids {
    /// Lines the scene hides, then lines over everything.
    pub hidden: Vec<Line3>,
    pub over: Vec<Line3>,
    /// The faces shown as selected or under the cursor.
    pub faces: Vec<Face>,
    /// The floor grid's spacing (0: none), and how far it reaches each way.
    pub grid: [f32; 2],
    /// Moves when a line changes, and when the grid does.
    pub lines_version: u64,
    pub version: u64,
    seen: Option<Key>,
}

/// A face held up in the 3D view (`draw_face_highlight`,
/// `draw_face_hover`): filled and outlined, and hidden by what is before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// Its triangles' corners.
    pub corners: Vec<[f32; 3]>,
    /// The ring about it.
    pub edge: Vec<[f32; 3]>,
    pub fill: [f32; 4],
    pub line: [f32; 4],
}

/// `HIGHLIGHT_BIAS`: how far off its face a highlight is, towards the eye.
pub const FACE_LIFT: f32 = 0.5;

#[derive(Clone, PartialEq)]
struct Key {
    playing: bool,
    links: bool,
    lines: u64,
    selection: Vec<ObjectRef>,
    /// `Scene::objects_version`, while a brush is selected.
    objects: u64,
    faces: Vec<Face>,
}

/// What the aids are made from this frame.
pub struct Want<'a> {
    pub playing: bool,
    pub links: bool,
    /// The grid's spacing and reach while it is shown.
    pub grid: Option<(i64, i64)>,
    pub selection: &'a [ObjectRef],
    pub objects_version: u64,
    pub faces: Vec<Face>,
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
        let grid = w.grid.filter(|_| !w.playing).map_or([0.0; 2], |(step, half)| [step.max(1) as f32, half as f32]);
        let brushes: Vec<ObjectRef> = w.selection.iter().filter(|o| matches!(o, ObjectRef::Brush(_))).copied().collect();
        let key = Key {
            playing: w.playing,
            links: w.links,
            lines: if w.playing { 0 } else { marks.lines_version },
            objects: if brushes.is_empty() || w.playing { 0 } else { w.objects_version },
            selection: brushes,
            faces: if w.playing { Vec::new() } else { w.faces.clone() },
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
        self.faces.clone_from(&key.faces);
        for f in &key.faces {
            let next = f.edge.iter().cycle().skip(1);
            let on = Line3 { width: 2.0, colour: f.line, lift: FACE_LIFT, ..Line3::default() };
            self.hidden.extend(f.edge.iter().zip(next).map(|(&a, &b)| Line3 { a, b, ..on }));
        }
        if !w.playing {
            let (hidden, over) = marks.lines();
            self.hidden.extend(hidden);
            self.over = over;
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
