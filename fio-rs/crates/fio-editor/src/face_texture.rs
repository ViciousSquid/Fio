//! Reading and writing one brush face's texture transform
//! (`editor/face_texture.py`), and what the main window does with it: the
//! Surface Inspector's Fit, Natural, Axial, Flip and Match Grid, the
//! Page Up / Page Down turn, and Tools > Autocaulk.
//!
//! Every function works on a brush's record: the caller makes the undo step
//! (`Command::SetBrushRecord`, `Command::Burst`). A face has one material
//! record (`fio_geometry::faces`), which the renderer draws, so the
//! inspector and the picture cannot disagree.

use crate::editor::Editor;
use fio_geometry::brush::{self, Solve};
use fio_geometry::convex::{face_uv_projection_of, natural_repeats};
use fio_geometry::faces::{self, MaterialEdit};
use fio_geometry::py::pval;
use fio_geometry::{kinds, patch, py, tool_textures};
use fio_json::{Map, Value};

/// The texture size a face is measured with when its image cannot be read
/// (`DEFAULT_TEXTURE_SIZE`, the renderer's own).
pub const DEFAULT_TEXTURE_SIZE: (f64, f64) = (128.0, 128.0);

/// A face's mapping, defaulted where it was never touched
/// (`get_transform`).
#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    pub texture: Option<String>,
    pub shift: (f64, f64),
    pub scale: (f64, f64),
    pub angle: f64,
    pub natural: bool,
}

/// What [`set_transform`] writes; `None` leaves a value as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Set {
    pub shift: Option<(f64, f64)>,
    pub scale: Option<(f64, f64)>,
    pub angle: Option<f64>,
    pub texture: Option<String>,
    pub natural: Option<bool>,
}

/// `is_tool_face`: clip, nodraw, trigger, gravity: always at natural size.
pub fn is_tool_face(rec: &Map, key: &str) -> bool {
    faces::face_record(rec, key)
        .texture
        .as_deref()
        .is_some_and(faces::is_tool_texture)
}

/// `get_transform(brush, face_key, texture_size)`: with a texture size, a
/// Natural face answers with the repeats it is drawn with now.
pub fn get_transform(rec: &Map, key: &str, texture_size: Option<(f64, f64)>) -> Transform {
    let r = faces::face_record(rec, key);
    let scale = match texture_size {
        Some(size) if r.uv_natural => natural_scale(rec, key, size),
        _ => r.uv_scale.unwrap_or((1.0, 1.0)),
    };
    Transform {
        texture: r.texture,
        shift: r.uv_shift.unwrap_or((0.0, 0.0)),
        scale,
        angle: r.uv_angle.unwrap_or(0.0),
        natural: r.uv_natural,
    }
}

/// `set_transform`: write any part of a face's mapping. An explicit scale
/// turns Natural off (unless `natural` says otherwise); a tool texture
/// keeps no scale. False when `key` names no face.
pub fn set_transform(rec: &mut Map, key: &str, set: &Set) -> bool {
    let (mut scale, mut natural) = (set.scale, set.natural);
    let tool = match &set.texture {
        Some(t) => faces::is_tool_texture(t),
        None => is_tool_face(rec, key),
    };
    if tool {
        (scale, natural) = (None, None);
    }
    if scale.is_some() && natural.is_none() {
        natural = Some(false);
    }
    let pair = |(a, b): (f64, f64)| pval(a, b);
    let edit = MaterialEdit {
        texture: set.texture.clone().map(Value::Str),
        uv_scale: scale.map(pair),
        uv_shift: set.shift.map(pair),
        uv_angle: set.angle.map(Value::Float),
        uv_natural: natural.map(Value::Bool),
    };
    faces::set_face_material(rec, key, &edit)
}

/// `face_extent`: the face's size in world units along its texture axes.
pub fn face_extent(rec: &Map, key: &str) -> (f64, f64) {
    if brush::is_curve(rec) {
        if let Some(e) = rec
            .get(patch::KEY)
            .and_then(Value::as_object)
            .and_then(curve_extent)
        {
            return e;
        }
    } else if faces::has_geometry(rec) {
        if let Some(c) = brush::local_convex(rec, &Solve).filter(|c| c.is_valid()) {
            if let Some(i) = (0..c.face_count()).find(|&i| c.face(i).key() == key) {
                let p = face_uv_projection_of(&c, i);
                return (p.eu, p.ev);
            }
        }
    }
    let size = py::size_of(rec);
    match key {
        "west" | "east" => (size.z, size.y),
        "down" | "top" => (size.x, size.z),
        _ => (size.x, size.y),
    }
}

/// `PatchMesh.extent`: the surface's mean length along u and v, or a cap
/// texture's flat span.
fn curve_extent(p: &Map) -> Option<(f64, f64)> {
    let (rows, cols, pos) = patch::surface_points(p)?;
    let at = |r: usize, c: usize| pos[r * cols + c];
    if p.get("cap_texture").is_some_and(Value::truthy) {
        // Flat along the axis its normals face most, over the bounds.
        let mut n = [0.0f64; 3];
        for r in 1..rows {
            for c in 1..cols {
                let v = (at(r, c) - at(r - 1, c - 1)).cross(at(r - 1, c) - at(r, c - 1));
                for (n, v) in n.iter_mut().zip([v.x, v.y, v.z]) {
                    *n += v;
                }
            }
        }
        let axis = (0..3).fold(0, |b, k| if n[k].abs() > n[b].abs() { k } else { b });
        let (a, b) = [(1, 2), (0, 2), (0, 1)][axis];
        let span = |k: usize| {
            let v = |i: usize| [pos[i].x, pos[i].y, pos[i].z][k];
            let (lo, hi) = (0..pos.len()).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), i| {
                (l.min(v(i)), h.max(v(i)))
            });
            (hi - lo).max(1e-6)
        };
        return Some((span(a), span(b)));
    }
    let mut eu = 0.0;
    for r in 0..rows {
        for c in 1..cols {
            eu += (at(r, c) - at(r, c - 1)).length();
        }
    }
    let mut ev = 0.0;
    for r in 1..rows {
        for c in 0..cols {
            ev += (at(r, c) - at(r - 1, c)).length();
        }
    }
    Some(((eu / rows as f64).max(1e-6), (ev / cols as f64).max(1e-6)))
}

/// `natural_scale`: the repeats that draw one texel per world unit.
pub fn natural_scale(rec: &Map, key: &str, texture_size: (f64, f64)) -> (f64, f64) {
    let (w, h) = face_extent(rec, key);
    natural_repeats(w, h, texture_size)
}

/// `apply_fit`: the texture `repeat` times across the face, shift and
/// rotation cleared. Nothing for a tool texture.
pub fn apply_fit(rec: &mut Map, key: &str, repeat: (f64, f64)) {
    if is_tool_face(rec, key) {
        return;
    }
    set_transform(
        rec,
        key,
        &Set {
            shift: Some((0.0, 0.0)),
            scale: Some(repeat),
            angle: Some(0.0),
            ..Default::default()
        },
    );
}

/// `apply_natural`: a constant texel size from now on.
pub fn apply_natural(rec: &mut Map, key: &str, texture_size: (f64, f64)) {
    let scale = natural_scale(rec, key, texture_size);
    set_transform(
        rec,
        key,
        &Set {
            shift: Some((0.0, 0.0)),
            scale: Some(scale),
            natural: Some(true),
            ..Default::default()
        },
    );
}

/// `apply_axial`: back onto the world axes at natural size, dropping the
/// texture basis that turned with the brush.
pub fn apply_axial(rec: &mut Map, key: &str, texture_size: (f64, f64)) {
    if faces::has_geometry(rec) {
        if let Some(i) = faces::plane_for_key(rec, key) {
            if let Some(p) = brush::planes_mut(rec).and_then(|p| p[i].as_object_mut()) {
                p.remove("uv_u");
                p.remove("uv_v");
            }
            brush::invalidate_geometry_cache(rec);
        }
    }
    let scale = natural_scale(rec, key, texture_size);
    set_transform(
        rec,
        key,
        &Set {
            shift: Some((0.0, 0.0)),
            scale: Some(scale),
            angle: Some(0.0),
            ..Default::default()
        },
    );
}

/// `flip`: mirror the texture by negating a scale axis.
pub fn flip(rec: &mut Map, key: &str, horizontal: bool, vertical: bool) {
    let (mut su, mut sv) = get_transform(rec, key, None).scale;
    if horizontal {
        su = -su;
    }
    if vertical {
        sv = -sv;
    }
    set_transform(
        rec,
        key,
        &Set {
            scale: Some((su, sv)),
            ..Default::default()
        },
    );
}

/// The Value/Step grid's steps ([`match_grid`]); 0 leaves a value alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steps {
    pub shift: (f64, f64),
    pub scale: (f64, f64),
    pub angle: f64,
}

/// `match_grid`: every value to the nearest multiple of its own step.
pub fn match_grid(rec: &mut Map, key: &str, steps: &Steps) {
    let t = get_transform(rec, key, None);
    let snap = |v: f64, step: f64| {
        if step == 0.0 {
            v
        } else {
            (v / step).round_ties_even() * step
        }
    };
    set_transform(
        rec,
        key,
        &Set {
            shift: Some((
                snap(t.shift.0, steps.shift.0),
                snap(t.shift.1, steps.shift.1),
            )),
            scale: Some((
                snap(t.scale.0, steps.scale.0),
                snap(t.scale.1, steps.scale.1),
            )),
            angle: Some(snap(t.angle, steps.angle)),
            ..Default::default()
        },
    );
}

/// `rotate_textures`: the face's texture turned by `delta` degrees; its new
/// angle, 0 to 360.
pub fn turn(rec: &mut Map, key: &str, delta: f64) -> f64 {
    let angle = (get_transform(rec, key, None).angle + delta).rem_euclid(360.0);
    set_transform(
        rec,
        key,
        &Set {
            angle: Some(angle),
            ..Default::default()
        },
    );
    angle
}

/// `settle_clip_brushes` on one brush: clip or nodraw on every face, it
/// becomes the plain solid brush such a brush always is. What the toast says
/// when that dropped anything; any other brush is left alone.
pub fn settle_clip(rec: &mut Map) -> Option<String> {
    let kind = kinds::solid_tool_kind(rec)?;
    let dropped = kinds::make_clip(rec);
    if dropped.is_empty() {
        return None;
    }
    let name = rec.get("name").and_then(Value::as_str).unwrap_or("");
    Some(format!(
        "{} is a {kind} brush now -- always solid, unseen in Play: dropped {}",
        if name.is_empty() { "Brush" } else { name },
        dropped.join(", ")
    ))
}

/// A brush as the occlusion test sees it: its `pos` and `size`.
struct Slab {
    pos: [f64; 3],
    size: [f64; 3],
}

impl Slab {
    fn of(rec: &Map) -> Slab {
        let (p, s) = (py::pos_of(rec), py::size_of(rec));
        Slab {
            pos: [p.x, p.y, p.z],
            size: [s.x, s.y, s.z],
        }
    }

    /// The sample point of `_is_face_occluded`: a unit off the face's middle.
    fn outside(&self, tag: &str) -> [f64; 3] {
        let (axis, sign) = match tag {
            "north" => (2, 1.0),
            "south" => (2, -1.0),
            "east" => (0, 1.0),
            "west" => (0, -1.0),
            "top" => (1, 1.0),
            _ => (1, -1.0),
        };
        let mut p = self.pos;
        p[axis] += sign * self.size[axis] / 2.0 + sign;
        p
    }

    fn holds(&self, p: [f64; 3]) -> bool {
        (0..3).all(|k| {
            let half = self.size[k] / 2.0;
            self.pos[k] - half - 1.0 <= p[k] && p[k] <= self.pos[k] + half + 1.0
        })
    }
}

impl Editor {
    /// `autocaulk`: nodraw on every box face whose middle another solid
    /// brush covers, as one undo step. How many faces it changed.
    pub fn autocaulk(&mut self) -> usize {
        let records = &self.world.brushes.records;
        let solid: Vec<usize> = (0..records.len())
            .filter(|&r| {
                let b = &records[r];
                b.get("operation").and_then(Value::as_str) != Some("subtract")
                    && !["is_trigger", "is_fog", "is_gravity_volume"]
                        .iter()
                        .any(|k| py::truthy(b, k))
            })
            .collect();
        let slabs: Vec<Slab> = solid.iter().map(|&r| Slab::of(&records[r])).collect();
        let index = Columns::new(&slabs);
        let mut edits: Vec<(usize, Map)> = Vec::new();
        let mut caulked = 0;
        for (i, &row) in solid.iter().enumerate() {
            let rec = &records[row];
            if kinds::has_behaviour(rec) || kinds::has_shader(rec) || faces::has_geometry(rec) {
                continue;
            }
            let mut out: Option<Map> = None;
            for tag in faces::FACE_TAGS {
                let texture = faces::box_record(rec, tag).texture;
                if texture.as_deref().is_some_and(faces::is_nodraw_texture) {
                    continue;
                }
                let p = slabs[i].outside(tag);
                if index.near(p).any(|j| j != i && slabs[j].holds(p)) {
                    let edit = MaterialEdit::default().texture(tool_textures::NODRAW);
                    faces::set_face_material(out.get_or_insert_with(|| rec.clone()), tag, &edit);
                    caulked += 1;
                }
            }
            if let Some(mut rec) = out {
                // Buried on every side: a plain nodraw brush now.
                settle_clip(&mut rec);
                edits.push((row, rec));
            }
        }
        self.begin("Autocaulk");
        for (row, rec) in edits {
            let h = self.world.brushes.handle(row);
            self.edit_brush(h, |r| *r = rec);
        }
        self.commit();
        caulked
    }
}

/// The brushes by the x-z cell they lie in, so that Autocaulk on a large map
/// tests each sample against its neighbours and not against every brush
/// (Python's loop is quadratic). The answers are the same.
struct Columns {
    cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
    /// Brushes too large to list in every cell they cover.
    wide: Vec<usize>,
}

impl Columns {
    const CELL: f64 = 256.0;

    fn cell(v: f64) -> i64 {
        (v / Self::CELL).floor() as i64
    }

    fn new(slabs: &[Slab]) -> Columns {
        let mut c = Columns {
            cells: Default::default(),
            wide: Vec::new(),
        };
        for (i, s) in slabs.iter().enumerate() {
            let span = |k: usize| {
                let half = s.size[k] / 2.0 + 1.0;
                (Self::cell(s.pos[k] - half), Self::cell(s.pos[k] + half))
            };
            let ((x0, x1), (z0, z1)) = (span(0), span(2));
            if (x1.saturating_sub(x0)).saturating_mul(z1.saturating_sub(z0)) > 256
                || x1.saturating_sub(x0) > 256
                || z1.saturating_sub(z0) > 256
            {
                c.wide.push(i);
                continue;
            }
            for x in x0..=x1 {
                for z in z0..=z1 {
                    c.cells.entry((x, z)).or_default().push(i);
                }
            }
        }
        c
    }

    fn near(&self, p: [f64; 3]) -> impl Iterator<Item = usize> + '_ {
        let cell = self.cells.get(&(Self::cell(p[0]), Self::cell(p[2])));
        cell.into_iter().flatten().chain(&self.wide).copied()
    }
}
