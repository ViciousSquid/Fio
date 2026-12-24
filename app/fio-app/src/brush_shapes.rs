//! Brushes as plain shapes, for what draws them other than as surfaces:
//! the trigger, gravity, section and clip volumes the editor shows see-through
//! (`draw_lit_brushes_optimized(is_transparent_pass=True)`,
//! `overlay_geometry.clip_triangles`), and every brush's true edges for the
//! Wireframe display (`renderer/forward/wireframe/edges.py`).
//!
//! A [`Shapes`] follows the brush journal by a cursor of its own and holds
//! only the kinds it was made for, so an idle frame looks at nothing and an
//! edit at the brushes it touched. GPU-free.

use std::collections::BTreeMap;

use fio_geometry::{brush, faces, kinds};
use fio_json::{Map, Value};
use fio_physics::inputs::{Following, Moved};
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::store::brush_flags as bf;
use fio_world::{Handle, World};

use crate::see_through::Pose;

/// View > Display (`brush_display_mode`), in its order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Display {
    /// Each brush's true edges, models and terrain as lines, coloured by
    /// their distance.
    Wireframe,
    /// Every brush, model and terrain shaded in its colour, no textures.
    SolidLit,
    #[default]
    Textured,
    /// Textured, with every brush's triangles over it in white.
    Overlay,
}

impl Display {
    pub const ALL: [Display; 4] = [
        Display::Wireframe,
        Display::SolidLit,
        Display::Textured,
        Display::Overlay,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Display::Wireframe => "Wireframe",
            Display::SolidLit => "Solid Lit",
            Display::Textured => "Textured",
            Display::Overlay => "Overlay",
        }
    }

    /// The mode Play shows: Wireframe and Overlay as they are, anything
    /// else Textured (`qt_game_view`: Solid Lit is an editing aid).
    pub fn in_play(self) -> Display {
        match self {
            Display::SolidLit => Display::Textured,
            d => d,
        }
    }
}

/// What a brush is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Trigger,
    Gravity,
    Section,
    Clip,
    /// Any other brush that is drawn: water and glass too, fog not.
    Body,
}

/// `tool_textures`' colours of the volumes (`_TRIGGER_COLOR`,
/// `_GRAVITY_COLOR`).
pub const TRIGGER_COLOUR: [f32; 3] = [0.0, 1.0, 1.0];
pub const GRAVITY_COLOUR: [f32; 3] = [0.62, 0.32, 1.0];
/// A section's (the native editor's own).
pub const SECTION_COLOUR: [f32; 3] = [1.0, 0.47, 0.75];

/// World units one repeat of the clip texture covers.
pub const CLIP_TILE: f32 = 128.0;

/// One brush's shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub handle: Handle,
    pub kind: Kind,
    /// Its faces' triangles (position, normal), counter-clockwise seen from
    /// outside; none for a [`Kind::Body`].
    pub tris: Vec<[f32; 6]>,
    /// Its edges, two points each, each edge once.
    pub edges: Vec<[f32; 3]>,
    pub lo: [f32; 3],
    pub hi: [f32; 3],
}

/// The kind of brush `rec` is, if it is one that is drawn while editing.
pub fn kind(rec: &Map, flags: u16) -> Option<Kind> {
    if flags & (bf::HIDDEN | bf::DISABLED) != 0 || brush::is_curve(rec) {
        return None;
    }
    // `_brush_class_bits`' order: gravity before water, fog, glass and glow,
    // which come before a trigger.
    if kinds::is_gravity_volume(rec) {
        return Some(Kind::Gravity);
    }
    if kinds::is_section(rec) {
        return Some(Kind::Section);
    }
    if kinds::is_fog(rec) {
        return None;
    }
    let special = kinds::is_water_brush(rec)
        || match rec.get("shader").and_then(Value::as_str) {
            Some("Glass") => true,
            // Switched off, it is an ordinary brush.
            Some("Glow") => !rec.get("glow_off").is_some_and(Value::truthy),
            _ => false,
        };
    if !special && flags & bf::TRIGGER != 0 {
        return Some(Kind::Trigger);
    }
    if faces::is_clip(rec) {
        return Some(Kind::Clip);
    }
    Some(Kind::Body)
}

/// The shape of `rec`, if it has one.
pub fn shape(rec: &Map, handle: Handle, kind: Kind) -> Option<Shape> {
    let s = brush::get_shape(rec, &brush::Solve).filter(|s| s.is_valid())?;
    let at = |i: u32| {
        let v = s.mesh.verts[i as usize];
        [v.x as f32, v.y as f32, v.z as f32]
    };
    let mut tris = Vec::new();
    let mut pairs = Vec::new();
    for face in s.faces() {
        let ring = &face.indices;
        if ring.len() < 3 {
            continue;
        }
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            pairs.push((a.min(b), a.max(b)));
        }
        if kind != Kind::Body {
            let n = [face.normal.x, face.normal.y, face.normal.z].map(|v| v as f32);
            let v = |k: usize| {
                let p = at(ring[k]);
                [p[0], p[1], p[2], n[0], n[1], n[2]]
            };
            for t in 1..ring.len() - 1 {
                tris.extend([v(0), v(t), v(t + 1)]);
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    let edges: Vec<[f32; 3]> = pairs.iter().flat_map(|&(a, b)| [at(a), at(b)]).collect();
    if edges.is_empty() {
        return None;
    }
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in &edges {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    Some(Shape {
        handle,
        kind,
        tris,
        edges,
        lo,
        hi,
    })
}

/// `_clip_uv`: a point's coordinates in the clip texture on a face with
/// normal `n`: by the axis it faces most, upright and read the right way
/// round from outside. (v runs down: the images are held top row first.)
pub fn clip_uv(p: [f32; 3], n: [f32; 3]) -> [f32; 2] {
    // `np.argmax`: the first of equals.
    let mut axis = 0;
    for a in 1..3 {
        if n[a].abs() > n[axis].abs() {
            axis = a;
        }
    }
    let sign = if n[axis] >= 0.0 { 1.0 } else { -1.0 };
    let (u, v) = match axis {
        0 => (-p[2] * sign, p[1]),
        1 => (p[0], p[2] * sign),
        _ => (p[0] * sign, p[1]),
    };
    [u / CLIP_TILE, 1.0 - v / CLIP_TILE]
}

/// The brushes of some kinds, as shapes, by slot.
#[derive(Default)]
pub struct Shapes {
    cursor: Option<Cursor>,
    /// Drawn as they are now (a mover in Play where it stands).
    pub rows: BTreeMap<u32, Shape>,
    /// Moves when a row came, went or changed.
    pub version: u64,
    /// The rows Play may move, as authored, with the centre their runtime
    /// transform carries them from.
    dynamic: BTreeMap<u32, (Shape, [f64; 3])>,
    posed: BTreeMap<u32, fio_geometry::placement::Runtime>,
    /// Those of them made anew since the last [`Shapes::pose`], and how far
    /// that has followed what moves.
    due: Vec<u32>,
    moved: Following,
}

impl Shapes {
    /// Take what the journal names since the last call (every brush the
    /// first time) and keep those `wants` takes.
    pub fn sync(&mut self, world: &mut World, wants: impl Fn(Kind) -> bool) {
        let every = |w: &World| -> Vec<u32> {
            (0..w.brushes.len())
                .map(|r| w.brushes.handle(r).slot)
                .collect()
        };
        let slots: Vec<u32> = match self.cursor {
            Some(c) => match world.drain_brushes(c) {
                Drained::Rows(rows) => rows.into_iter().map(|(s, _)| s).collect(),
                Drained::Overflow => {
                    self.forget();
                    every(world)
                }
            },
            None => {
                self.cursor = Some(world.subscribe_brushes(ALL));
                self.forget();
                every(world)
            }
        };
        fio_prof::tally::rows(slots.len());
        for slot in slots {
            let row = world.brushes.slot_row(slot);
            let now = row.and_then(|row| {
                let rec = &world.brushes.records[row];
                let k = kind(rec, world.brushes.flags[row]).filter(|k| wants(*k))?;
                shape(rec, world.brushes.handle(row), k)
            });
            self.posed.remove(&slot);
            match (row, &now) {
                (Some(row), Some(s))
                    if fio_geometry::placement::is_dynamic(&world.brushes.records[row]) =>
                {
                    let b = fio_geometry::placement::authored_box(
                        &world.brushes.records[row],
                        &brush::Solve,
                    );
                    self.dynamic.insert(slot, (s.clone(), [b[0], b[1], b[2]]));
                    self.due.push(slot);
                }
                _ => {
                    self.dynamic.remove(&slot);
                }
            }
            if self.rows.get(&slot) != now.as_ref() {
                match now {
                    Some(s) => self.rows.insert(slot, s),
                    None => self.rows.remove(&slot),
                };
                self.version += 1;
            }
        }
    }

    fn forget(&mut self) {
        self.rows.clear();
        self.dynamic.clear();
        self.posed.clear();
        self.version += 1;
    }

    /// Stop following the world (the mode that shows these went off).
    pub fn stop(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            if world.owns_brush_cursor(c) {
                world.unsubscribe_brushes(c);
            }
            self.forget();
        }
    }

    /// The rows Play moves, where they are now (`runtime`: `None` while
    /// editing, which puts them back).
    pub fn pose(&mut self, world: &World, runtime: Option<&dyn fio_physics::MoverRuntime>) {
        let mut changed = false;
        let mut slots = std::mem::take(&mut self.due);
        match self.moved.look(runtime) {
            Moved::These(moved) => slots.extend(moved.iter().map(|h| h.slot)),
            Moved::Any => slots.extend(self.dynamic.keys()),
        }
        for slot in slots {
            let Some((authored, home)) = self.dynamic.get(&slot) else {
                continue;
            };
            let rt = runtime
                .filter(|_| world.brushes.row(authored.handle).is_some())
                .and_then(|r| r.runtime(authored.handle));
            let now = match rt {
                Some(rt) => {
                    if self.posed.insert(slot, rt) == Some(rt) {
                        continue;
                    }
                    let pose = Pose::new(*home, &rt);
                    let mut s = authored.clone();
                    for v in &mut s.tris {
                        pose.vertex(v, true);
                    }
                    for p in &mut s.edges {
                        pose.vertex(p, false);
                    }
                    s
                }
                None if self.posed.remove(&slot).is_some() => authored.clone(),
                None => continue,
            };
            if self.rows.get(&slot) != Some(&now) {
                self.rows.insert(slot, now);
                changed = true;
            }
        }
        self.version += u64::from(changed);
    }
}

/// The volumes only the editor shows, and how it shows them.
#[derive(Default)]
pub struct Tools {
    pub shapes: Shapes,
    /// `[Display] ToolOpacity`, 0..1.
    pub opacity: f32,
    /// View > Opaque Triggers: filled, else their edges.
    pub filled: bool,
    /// Off in Play.
    pub shown: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(s: &str) -> Map {
        match fio_json::parse(s).unwrap() {
            Value::Object(m) => m,
            _ => panic!(),
        }
    }

    fn handle() -> Handle {
        Handle { slot: 0, gen: 0 }
    }

    #[test]
    fn a_box_is_its_twelve_edges_and_faces_wound_outward() {
        let r = rec(r#"{"pos": [10, 0, 0], "size": [20, 40, 60]}"#);
        let s = shape(&r, handle(), Kind::Trigger).unwrap();
        assert_eq!(s.edges.len(), 24);
        assert_eq!((s.lo, s.hi), ([0.0, -20.0, -30.0], [20.0, 20.0, 30.0]));
        assert_eq!(s.tris.len(), 36);
        for t in s.tris.chunks_exact(3) {
            let e = |k: usize, a: usize| t[k][a] - t[0][a];
            let c = [
                e(1, 1) * e(2, 2) - e(1, 2) * e(2, 1),
                e(1, 2) * e(2, 0) - e(1, 0) * e(2, 2),
                e(1, 0) * e(2, 1) - e(1, 1) * e(2, 0),
            ];
            assert!((0..3).map(|a| c[a] * t[0][3 + a]).sum::<f32>() > 0.0);
        }
        // Only the volumes are filled: a body is its edges alone.
        assert!(shape(&r, handle(), Kind::Body).unwrap().tris.is_empty());
    }

    #[test]
    fn a_brush_is_what_python_classes_it() {
        let k = |s: &str, f: u16| kind(&rec(s), f);
        let t = bf::TRIGGER;
        assert_eq!(k(r#"{"is_trigger": true}"#, t), Some(Kind::Trigger));
        assert_eq!(k("{}", 0), Some(Kind::Body));
        assert_eq!(
            k(
                &format!(r#"{{"{}": true, "is_trigger": true}}"#, kinds::GRAVITY_FLAG),
                t
            ),
            Some(Kind::Gravity)
        );
        assert_eq!(k(r#"{"is_section": true}"#, 0), Some(Kind::Section));
        assert_eq!(k("{}", bf::HIDDEN), None);
        assert_eq!(k(r#"{"shader": "Glass"}"#, t), Some(Kind::Body));
        let glow = |off| k(&format!(r#"{{"shader": "Glow", "glow_off": {off}}}"#), t);
        assert_eq!(
            (glow(false), glow(true)),
            (Some(Kind::Body), Some(Kind::Trigger))
        );
        let all = r#"{"textures": {"top": "tools/clip.jpg", "down": "tools/clip.jpg", "north": "tools/clip.jpg", "south": "tools/clip.jpg", "east": "tools/clip.jpg", "west": "tools/clip.jpg"}}"#;
        assert_eq!(k(all, 0), Some(Kind::Clip));
    }

    #[test]
    fn the_clip_texture_reads_upright_from_outside() {
        let uv = |p, n| {
            let [u, v] = clip_uv(p, n);
            [u * CLIP_TILE, (1.0 - v) * CLIP_TILE]
        };
        let p = [1.0, 2.0, 3.0];
        // `_clip_uv`, each axis both ways.
        assert_eq!(uv(p, [1.0, 0.0, 0.0]).map(f32::round), [-3.0, 2.0]);
        assert_eq!(uv(p, [-1.0, 0.0, 0.0]).map(f32::round), [3.0, 2.0]);
        assert_eq!(uv(p, [0.0, 1.0, 0.0]).map(f32::round), [1.0, 3.0]);
        assert_eq!(uv(p, [0.0, -1.0, 0.0]).map(f32::round), [1.0, -3.0]);
        assert_eq!(uv(p, [0.0, 0.0, 1.0]).map(f32::round), [1.0, 2.0]);
        assert_eq!(uv(p, [0.0, 0.0, -1.0]).map(f32::round), [-1.0, 2.0]);
    }
}
