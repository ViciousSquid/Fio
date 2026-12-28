//! What the editor's views draw about the map beside its surfaces: each
//! entity's icon, model wireframe, radius, facing arrow and name; the
//! portals, the light volumes; the links between objects (`view_links`);
//! and the 3D view's outlines of the same (`editor/view_2d.py`,
//! `engine/view_light_volumes.py`, `engine/renderer/core/overlays.py`).
//!
//! GPU-free. A mark ([`Mark`]) is one instance in world space with its
//! sizes in pixels, so one set serves the three 2D views at any zoom, and
//! panning or zooming derives nothing. Each entity's marks are derived when
//! the World's journal names it, when it is selected or filtered, or when
//! its model arrives, and only they are uploaded. An idle frame does a few
//! compares.

use std::collections::HashSet;
use std::sync::Arc;

use fio_geometry::py::py_float;
use fio_json::{Map, Value};
use fio_logic::pystr::{py_str, py_strip};
use fio_sim::entity_rows::{class_of, isa, ClassFacts};
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::{ObjectRef, World};

use crate::model_wire::Wire;
use crate::scene::{Pool, Span};
use crate::view_links::{end_of, position, Kind, Link, Links};

/// What a mark is drawn as (`Mark::kind`'s low byte).
pub mod shape {
    /// `a` to `b`, `size` px wide.
    pub const LINE: u32 = 1;
    /// An arrowhead `size` px long, its tip at `b`, coming from `a`.
    pub const HEAD: u32 = 2;
    /// From `a` along `b` (world units), at least `extra` px long, `size`
    /// px wide.
    pub const VECTOR: u32 = 3;
    /// The arrowhead of a [`VECTOR`].
    pub const VECTOR_HEAD: u32 = 4;
    /// A disc about `a`: radius `b.x` world units and `extra` px.
    pub const DISC: u32 = 5;
    /// Its edge, `size` px wide.
    pub const RING: u32 = 6;
    /// A box about `a`: half extents `b` world units and `extra` px.
    pub const BOX: u32 = 7;
    /// Its edge, `size` px wide.
    pub const FRAME: u32 = 8;
    /// The image `tex` about `a`, `size` by `extra` px.
    pub const SPRITE: u32 = 9;
    /// The image `tex` about `a`, half extents `b` world units: a picture
    /// that stands in the world, thin when looked at along it.
    pub const PICTURE: u32 = 13;
    /// A diamond about `a`, `extra` px each way.
    pub const DIAMOND: u32 = 10;
    /// A cross (+) about `a`, `extra` px each way, `size` px wide.
    pub const CROSS: u32 = 11;
    /// The ground under the line `a` to `b`, down (or up) to the height
    /// `extra`.
    pub const SLOPE: u32 = 12;
}
/// Its pen (Qt's `DashLine`, `DotLine`).
pub const DASH: u32 = 1 << 8;
pub const DOT: u32 = 2 << 8;
/// The views it is in (`ViewKind::ALL`'s order).
pub const VIEWS: [u32; 3] = [1 << 12, 1 << 13, 1 << 14];
pub const TOP: u32 = VIEWS[0];
pub const ALL_VIEWS: u32 = VIEWS[0] | VIEWS[1] | VIEWS[2];

/// One instance of the marks' pipeline (marks_gfx.rs).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Mark {
    pub a: [f32; 3],
    pub size: f32,
    pub b: [f32; 3],
    pub extra: f32,
    pub colour: [f32; 4],
    pub kind: u32,
    pub tex: u32,
    pub _pad: [u32; 2],
}

/// The marks' layers, in the order `View2D.paintEvent` paints them.
pub const UNDER: usize = 0;
/// (The model wireframes are between these two.)
pub const BODY: usize = 1;
pub const OVER: usize = 2;
const LAYERS: usize = 3;

/// Text beside a mark. It starts at the object's point, moved `side` times
/// `half` (world units, on the view's axes; down is the screen's) and `px`.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub at: [f64; 3],
    pub half: [f32; 3],
    pub side: [f32; 2],
    pub px: [f32; 2],
    pub text: Box<str>,
    pub colour: [u8; 4],
    pub bold: bool,
    pub views: u32,
}

/// An entity's model, for the 2D views' wireframes: column-major 3x4 (its
/// turn and scale, then where it is).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub model: u32,
    pub at: [[f32; 3]; 4],
    pub wire: Arc<Wire>,
}

/// A line of the 3D view (passes/aids.rs): `dash` is its dash and gap, in
/// world units (zero: solid) or, when negative, pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Line3 {
    pub a: [f32; 3],
    pub width: f32,
    pub b: [f32; 3],
    /// Pixels of an arrowhead at `b` (0: none).
    pub head: f32,
    pub colour: [f32; 4],
    pub dash: [f32; 2],
    /// 1: a disc of `width` px radius at `a` instead.
    pub disc: f32,
    /// World units it is drawn nearer the eye than it is (a line on a face).
    pub lift: f32,
}

#[derive(Default)]
struct Entity {
    gen: u32,
    spans: [Option<Span>; LAYERS],
    labels: Vec<Label>,
    model: Option<Placed>,
    /// Its model is still being read.
    waiting: bool,
    /// The 3D view's lines: hidden by what is before them, and not.
    hidden: Vec<Line3>,
    over: Vec<Line3>,
}

impl Entity {
    fn holds_more(&self) -> bool {
        !self.labels.is_empty() || !self.hidden.is_empty() || !self.over.is_empty()
    }
}

/// What the marks of an entity are derived from besides its record.
struct Ctx<'a> {
    world: &'a World,
    registry: &'a fio_entities::Registry,
    table: &'a fio_sim::entity_table::EntityTable,
    models: Option<&'a crate::models::Models>,
    textures: Option<&'a mut crate::textures::Textures>,
    links: &'a Links,
    selected: &'a HashSet<ObjectRef>,
    filtered: &'a HashSet<ObjectRef>,
    editing: bool,
    previews: Previews,
    icons: &'a mut std::collections::HashMap<Box<str>, [f64; 2]>,
}

/// The entities whose sight or blast radius is shown (the Properties
/// panel's eye buttons: `_sight_preview_thing`, `_explosion_preview_thing`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Previews {
    pub sight: Option<ObjectRef>,
    pub blast: Option<ObjectRef>,
}

pub struct ViewMarks {
    /// The terrains, as each 2D view shows them ([`ViewMarks::sync_ground`]).
    pub ground: [crate::view_ground::Ground; 3],
    pub terrains: crate::view_ground::Held,
    cursor: Option<Cursor>,
    /// See `Scene::set_editing`.
    pub(crate) editing: bool,
    entities: Vec<Option<Entity>>,
    pub layers: [Pool<Mark>; LAYERS],
    /// The links' lines and arrowheads (F12), and the portal pairs' lines.
    pub links_pool: Pool<Mark>,
    pub pairs_pool: Pool<Mark>,
    pub links: Links,
    registry: Option<fio_entities::Registry>,
    selected: HashSet<ObjectRef>,
    seen: Option<(u64, u64, Previews)>,
    /// The times the links were matched up, and the filters, when they were
    /// all placed.
    links_seen: Option<(usize, u64)>,
    /// Beside `drawn`: which link each is, and its marks in its pool.
    drawn_links: Vec<(Link, Option<Span>)>,
    /// Slots with something besides marks: text, 3D lines.
    extras: std::collections::BTreeSet<u32>,
    placed_slots: std::collections::BTreeSet<u32>,
    waiting: Vec<u32>,
    pub previews: Previews,
    /// The links shown: where each is, for the animated arrows and the 3D
    /// view.
    pub drawn: Vec<([f32; 3], [f32; 3], Kind)>,
    /// Moves when a mark, a wire or a link does.
    pub version: u64,
    /// Moves when a wireframe's model or place does.
    pub wires_version: u64,
    /// Moves when a line of the 3D view does.
    pub lines_version: u64,
    /// The size of each icon drawn, by its path (`fio_editor::marks::Shapes`).
    pub icons: std::collections::HashMap<Box<str>, [f64; 2]>,
    /// Entities derived by the last sync (tests: 0 on an idle frame).
    pub derived_last: usize,
}

impl Default for ViewMarks {
    fn default() -> Self {
        ViewMarks {
            ground: Default::default(),
            terrains: Default::default(),
            cursor: None,
            editing: false,
            entities: Vec::new(),
            layers: std::array::from_fn(|_| Pool::new(Mark::default())),
            links_pool: Pool::new(Mark::default()),
            pairs_pool: Pool::new(Mark::default()),
            links: Links::default(),
            registry: None,
            selected: HashSet::new(),
            seen: None,
            links_seen: None,
            drawn_links: Vec::new(),
            extras: Default::default(),
            placed_slots: Default::default(),
            waiting: Vec::new(),
            previews: Previews::default(),
            drawn: Vec::new(),
            version: 0,
            wires_version: 0,
            lines_version: 0,
            icons: Default::default(),
            derived_last: 0,
        }
    }
}

/// What the sync reads of the scene.
pub struct Sources<'a> {
    pub table: &'a fio_sim::entity_table::EntityTable,
    pub models: Option<&'a crate::models::Models>,
    pub textures: Option<&'a mut crate::textures::Textures>,
    pub selection: &'a [ObjectRef],
    pub filtered: &'a HashSet<ObjectRef>,
    pub filtered_version: u64,
    /// `ViewFilters::level_version`.
    pub groups_version: u64,
}

impl ViewMarks {
    /// Bring the marks up to date; whether anything changed.
    pub fn sync(&mut self, world: &mut World, mut s: Sources<'_>) -> bool {
        self.derived_last = 0;
        let linked = self.links.sync(world, s.groups_version);
        let models_version = s.models.map_or(0, |m| m.cache.version);
        let mut full = false;
        let mut slots: Vec<u32> = Vec::new();
        match self.cursor {
            None => {
                self.cursor = Some(world.subscribe_things(ALL));
                full = true;
            }
            Some(c) => match world.drain_things(c) {
                Drained::Overflow => full = true,
                Drained::Rows(rows) => slots.extend(rows.into_iter().map(|(s, _)| s)),
            },
        }
        let seen = (s.filtered_version, models_version, self.previews);
        if let Some((f, m, p)) = self.seen.filter(|was| *was != seen) {
            full |= f != s.filtered_version;
            if m != models_version {
                slots.append(&mut self.waiting);
            }
            if p != self.previews {
                slots.extend(
                    [p.sight, p.blast, self.previews.sight, self.previews.blast]
                        .into_iter()
                        .flatten()
                        .filter_map(slot_of),
                );
            }
        }
        self.seen = Some(seen);
        if s.selection.len() != self.selected.len()
            || s.selection.iter().any(|o| !self.selected.contains(o))
        {
            let now: HashSet<ObjectRef> = s.selection.iter().copied().collect();
            slots.extend(
                now.symmetric_difference(&self.selected)
                    .filter_map(|o| slot_of(*o)),
            );
            self.selected = now;
        }
        if linked {
            // A portal's colour says whether its partner is there.
            slots.extend(self.links.portals());
        }
        if self.registry.is_none() {
            self.registry = Some(fio_editor::default_registry(None));
        }
        if full {
            for l in &mut self.layers {
                l.clear();
            }
            self.entities.clear();
            self.extras.clear();
            self.placed_slots.clear();
            self.waiting.clear();
            slots = (0..world.things.len())
                .map(|r| world.things.handle(r).slot)
                .collect();
            self.lines_version += 1;
            self.wires_version += 1;
        } else {
            slots.sort_unstable();
            slots.dedup();
        }
        fio_prof::tally::rows(slots.len());
        let changed = full || !slots.is_empty();
        if changed {
            let registry = self.registry.as_ref().expect("made above");
            let mut ctx = Ctx {
                world,
                registry,
                table: s.table,
                models: s.models,
                textures: s.textures.take(),
                links: &self.links,
                selected: &self.selected,
                filtered: s.filtered,
                editing: self.editing,
                previews: self.previews,
                icons: &mut self.icons,
            };
            let mut out = Vec::with_capacity(slots.len());
            for &slot in &slots {
                let mut d = ctx.derive(slot);
                let row = ctx.world.things.slot_row(slot);
                if row.is_some_and(|r| ctx.world.things.is_parked(r)) {
                    if let Some(d) = d.as_mut() {
                        d.hidden.clear();
                        d.over.clear();
                    }
                }
                out.push((slot, d));
            }
            self.derived_last = out.len();
            for (slot, d) in out {
                self.put(slot, d);
            }
        }
        let key = (self.links.resolved, s.filtered_version);
        let moved = self.links.take_moved();
        let mut relink = self.links_seen != Some(key);
        if relink {
            self.links_seen = Some(key);
            self.place_links(world, s.filtered);
        } else if !moved.is_empty() {
            relink = self.move_links(world, &moved);
        }
        self.version += u64::from(changed || relink);
        changed || relink
    }

    fn put(&mut self, slot: u32, d: Option<Derived>) {
        let i = slot as usize;
        if self.entities.len() <= i {
            self.entities.resize_with(i + 1, || None);
        }
        let old = self.entities[i].take();
        let had_lines = old
            .as_ref()
            .is_some_and(|o| !o.hidden.is_empty() || !o.over.is_empty());
        let d = d.unwrap_or_default();
        let had = old.as_ref().and_then(|o| o.model.as_ref());
        if had != d.model.as_ref() {
            self.wires_version += 1;
        }
        let mut e = old.unwrap_or_default();
        if had_lines || !d.hidden.is_empty() || !d.over.is_empty() {
            if e.hidden != d.hidden || e.over != d.over {
                self.lines_version += 1;
            }
        }
        for (l, marks) in d.marks.iter().enumerate() {
            e.spans[l] = self.layers[l].place(e.spans[l], marks, |m| *m);
        }
        (e.gen, e.labels, e.model, e.waiting, e.hidden, e.over) =
            (d.gen, d.labels, d.model, d.waiting, d.hidden, d.over);
        if e.waiting {
            self.waiting.push(slot);
        }
        for (set, on) in [
            (&mut self.extras, e.holds_more()),
            (&mut self.placed_slots, e.model.is_some()),
        ] {
            if on {
                set.insert(slot);
            } else {
                set.remove(&slot);
            }
        }
        self.entities[i] = Some(e);
    }

    /// The links' marks, from where their ends are now.
    fn place_links(&mut self, world: &World, filtered: &HashSet<ObjectRef>) {
        self.drawn.clear();
        self.drawn_links.clear();
        self.links_pool.clear();
        self.pairs_pool.clear();
        for l in &self.links.links {
            if filtered.contains(&l.from) || filtered.contains(&l.to) {
                continue;
            }
            let (Some(a), Some(b)) = (position(world, l.from), position(world, l.to)) else {
                continue;
            };
            let (a, b) = (a.map(|v| v as f32), b.map(|v| v as f32));
            let pool = match l.kind {
                Kind::Pair => &mut self.pairs_pool,
                _ => &mut self.links_pool,
            };
            self.drawn.push((a, b, l.kind));
            let span = pool.place(None, &link_marks(a, b, l.kind), |m| *m);
            self.drawn_links.push((*l, span));
        }
        self.lines_version += 1;
    }

    /// The marks of the links with an end in `moved` alone, where they are;
    /// whether any of them is drawn.
    fn move_links(&mut self, world: &World, moved: &HashSet<(bool, u32)>) -> bool {
        let mut any = false;
        for (at, (l, span)) in self.drawn.iter_mut().zip(&mut self.drawn_links) {
            if !moved.contains(&end_of(l.from)) && !moved.contains(&end_of(l.to)) {
                continue;
            }
            let (Some(a), Some(b)) = (position(world, l.from), position(world, l.to)) else {
                continue;
            };
            let (a, b) = (a.map(|v| v as f32), b.map(|v| v as f32));
            let pool = match l.kind {
                Kind::Pair => &mut self.pairs_pool,
                _ => &mut self.links_pool,
            };
            *at = (a, b, l.kind);
            *span = pool.place(*span, &link_marks(a, b, l.kind), |m| *m);
            any = true;
        }
        self.lines_version += u64::from(any);
        any
    }

    /// The ground view `i` shows; whether it changed.
    pub fn sync_ground(
        &mut self,
        world: &World,
        i: usize,
        lo: [f64; 2],
        hi: [f64; 2],
        zoom: f64,
    ) -> bool {
        let changed = self.ground[i].sync(
            world,
            &mut self.terrains,
            fio_editor::ViewKind::ALL[i],
            lo,
            hi,
            zoom,
        );
        self.version += u64::from(changed);
        changed
    }

    /// Whether an I/O connection is drawn.
    pub fn has_io_links(&self) -> bool {
        self.drawn
            .iter()
            .any(|l| matches!(l.2, Kind::Logic | Kind::Io))
    }

    /// The text to write in the views.
    pub fn labels(&self) -> impl Iterator<Item = &Label> {
        self.extras
            .iter()
            .filter_map(|s| self.entities[*s as usize].as_ref())
            .flat_map(|e| &e.labels)
    }

    /// Every entity drawn as its model's wireframe.
    pub fn wires(&self) -> impl Iterator<Item = &Placed> {
        self.placed_slots
            .iter()
            .filter_map(|s| self.entities[*s as usize].as_ref()?.model.as_ref())
    }

    /// The 3D view's lines: those the scene hides, those over everything
    /// (the links apart).
    pub fn lines(&self) -> (Vec<Line3>, Vec<Line3>) {
        let mut out = (Vec::new(), Vec::new());
        fio_prof::tally::rows(self.extras.len());
        for e in self
            .extras
            .iter()
            .filter_map(|s| self.entities[*s as usize].as_ref())
        {
            out.0.extend_from_slice(&e.hidden);
            out.1.extend_from_slice(&e.over);
        }
        out
    }

    /// The links in the 3D view (`connection_segments`).
    pub fn link_lines(&self) -> Vec<Line3> {
        self.drawn
            .iter()
            .filter(|l| l.2 != Kind::Pair)
            .map(|&(a, b, k)| Line3 {
                a,
                b,
                width: 1.5,
                head: 9.0,
                colour: colour_3d(k),
                ..Line3::default()
            })
            .collect()
    }
}

/// One link's marks: its line and its arrowheads.
fn link_marks(a: [f32; 3], b: [f32; 3], link: Kind) -> Vec<Mark> {
    let (c, width, pen) = look(link);
    let mark = |kind: u32, a, b, size, colour| Mark {
        a,
        b,
        size,
        colour,
        kind: kind | ALL_VIEWS,
        ..Mark::default()
    };
    let mut out = vec![mark(shape::LINE | pen, a, b, width, c)];
    if link != Kind::Pair {
        // (`tex` 1: an I/O link's, travelling when they are animated.)
        let tex = u32::from(matches!(link, Kind::Logic | Kind::Io));
        out.push(Mark {
            tex,
            ..mark(shape::HEAD, a, b, 10.0, c)
        });
    }
    out
}

fn slot_of(o: ObjectRef) -> Option<u32> {
    match o {
        ObjectRef::Thing(h) => Some(h.slot),
        ObjectRef::Brush(_) => None,
    }
}

const fn c8(r: u8, g: u8, b: u8, a: u8) -> [f32; 4] {
    [
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ]
}

/// A link's colour, width and pen in the 2D views.
pub fn look(k: Kind) -> ([f32; 4], f32, u32) {
    match k {
        Kind::Logic => (c8(255, 255, 0, 200), 2.0, DOT),
        Kind::Io => (c8(0, 255, 255, 180), 2.0, DOT),
        Kind::Next => (c8(128, 128, 0, 200), 2.0, DASH),
        // (Navigation's own amber: a patrol is told from a mover's path.)
        Kind::Patrol => (c8(255, 176, 32, 150), 1.0, DOT),
        Kind::Path => (c8(38, 166, 154, 200), 1.0, DASH),
        Kind::Teleport => (c8(200, 100, 255, 200), 2.0, DASH),
        Kind::Pair => (c8(0, 200, 255, 140), 1.0, DASH),
    }
}

/// The word at a link's middle.
pub fn word(k: Kind) -> Option<(&'static str, [u8; 4])> {
    match k {
        Kind::Next => Some(("next", [128, 128, 0, 200])),
        Kind::Teleport => Some(("teleport", [240, 170, 255, 230])),
        _ => None,
    }
}

fn colour_3d(k: Kind) -> [f32; 4] {
    match k {
        Kind::Logic => [1.0, 1.0, 0.0, 1.0],
        Kind::Io => [0.0, 1.0, 1.0, 1.0],
        Kind::Next => [0.502, 0.502, 0.0, 1.0],
        Kind::Path => [0.15, 0.65, 0.60, 1.0],
        Kind::Patrol => [1.0, 0.69, 0.125, 1.0],
        Kind::Teleport => [0.78, 0.39, 1.0, 1.0],
        Kind::Pair => [0.0, 0.78, 1.0, 1.0],
    }
}

#[derive(Default)]
struct Derived {
    gen: u32,
    marks: [Vec<Mark>; LAYERS],
    labels: Vec<Label>,
    model: Option<Placed>,
    waiting: bool,
    hidden: Vec<Line3>,
    over: Vec<Line3>,
}

fn num(p: &Map, k: &str, default: f64) -> f64 {
    p.get(k)
        .and_then(py_float)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

fn vec3(v: Option<&Value>, default: [f64; 3]) -> [f64; 3] {
    let Some(a) = v.and_then(Value::as_array).filter(|a| a.len() >= 3) else {
        return default;
    };
    let mut out = [0.0; 3];
    for (o, v) in out.iter_mut().zip(a) {
        match py_float(v).filter(|f| f.is_finite()) {
            Some(f) => *o = f,
            None => return default,
        }
    }
    out
}

/// `get_show_radius`.
fn shown(p: &Map, k: &str) -> bool {
    match p.get(k) {
        Some(Value::Str(s)) => s.to_lowercase() == "true",
        v => v.is_some_and(Value::truthy),
    }
}

/// `Portal.is_active`.
fn active(p: &Map) -> bool {
    match p.get("active") {
        None | Some(Value::Bool(true)) => true,
        Some(Value::Bool(false)) => false,
        Some(v) => !matches!(py_str(v).to_lowercase().as_str(), "false" | "0" | "no"),
    }
}

/// A class's 2D icon (`Thing.pixmap_path`, `get_icon_pixmap`); None: it has
/// none.
pub fn icon_path(class: &str, props: &Map) -> Option<String> {
    let s = |n: &str| Some(format!("assets/sprites/{n}.png"));
    let own = |k: &str| {
        props
            .get(k)
            .filter(|v| v.truthy())
            .map(|v| py_str(v).replace('\\', "/"))
    };
    match class {
        "Light" => s("light"),
        "Speaker" => s("speaker"),
        "ReflectionProbe" => s("reflection_probe"),
        "Decal" => Some("assets/decal_button.png".into()),
        "Monster" => s("monster"),
        "LogicRelay" => s("logic_relay"),
        "LogicGate" => {
            let t = props
                .get("logic_type")
                .map(py_str)
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            let t = if ["and", "or", "xor", "nand", "nor", "not", "xnor"].contains(&t.as_str()) {
                t
            } else {
                "and".into()
            };
            s(&format!("logic_{t}"))
        }
        "LogicTimer" => s("logic_timer"),
        "LogicCommand" => s("logic_command"),
        "LogicState" => s("logic_state"),
        "LogicDice" => s("logic_dice"),
        "LogicSwap" => s("logic_swap"),
        "LogicCamera" => s("logic_camera"),
        "LogicSpawner" => s("logic_spawner"),
        "LevelChanger" => s("levelchanger"),
        "Shake" => s("shake"),
        "Effect" => s("fire"),
        "Prop" | "prop_physics" => own("sprite_path").or_else(|| s("pickup")),
        "Receptacle" => Some(fio_entities::goals::RECEPTACLE_SPRITE.into()),
        "Goal" => Some(fio_entities::goals::GOAL_SPRITE.into()),
        _ => own("sprite_path"),
    }
}

/// The way an entity looks along the ground in Play, for its `angle`: a
/// Monster (and everything of the runtime) along `(sin, cos)`, a
/// PlayerStart's player the way `game_angle` turns it. (Python's arrow is
/// `(cos, -sin)` for all of them, and the same on the front and side
/// views: it points where nothing looks.)
pub fn facing(class: &str, degrees: f64) -> [f64; 2] {
    let a = if class == "PlayerStart" {
        fio_sim::session::game_angle(degrees)
    } else {
        degrees.to_radians()
    };
    [fio_math::det::sin(a), fio_math::det::cos(a)]
}

const LABEL_POINTS_PX: f32 = 8.0 * 4.0 / 3.0;

impl Ctx<'_> {
    fn derive(&mut self, slot: u32) -> Option<Derived> {
        let w = self.world;
        let row = w.things.slot_row(slot)?;
        let h = w.things.handle(row);
        let o = ObjectRef::Thing(h);
        let mut d = Derived {
            gen: h.gen,
            ..Derived::default()
        };
        // While editing, what the streaming has switched off is marked in the
        // 2D views as ever, and not in the 3D view.
        use fio_world::store::thing_flags::{HIDDEN, HIDDEN_ITSELF};
        let hidden = if self.editing { HIDDEN_ITSELF } else { HIDDEN };
        if w.things.flags[row] & hidden != 0 || self.filtered.contains(&o) {
            return Some(d);
        }
        let props = &w.things.props[row];
        let class = class_of(self.registry, &w.things.kind[row], props);
        let p = w.things.pos[row];
        let at = [p.x, p.y, p.z];
        let mut m = Drawing {
            d: &mut d,
            a: at.map(|v| v as f32),
            at,
            selected: self.selected.contains(&o),
        };
        if class.is(isa::LIGHT_VOLUME) {
            m.light_volume(props);
            return Some(d);
        }
        if self.previews.blast == Some(o)
            && (props.get("explosive").is_some_and(Value::truthy) || class.is(isa::EFFECT))
        {
            let r = num(props, "explosion_radius", 192.0);
            m.circle(r, c8(204, 85, 0, 40), c8(204, 85, 0, 220), DASH);
            m.radius_label(r, format!("{} u", py_num(r)), [255, 150, 70, 255]);
        }
        let mode = props
            .get("render_mode")
            .map_or("model".into(), py_str)
            .to_lowercase();
        let start = class.is(isa::EDITOR_MODEL);
        let has_model =
            start || (props.get("model_path").is_some_and(Value::truthy) && mode == "model");
        // What the selection frames and the name stands under: a centre
        // from the entity's point, half extents (world), and pixels.
        let mut frame = ([0.0f32; 3], [0.0f32; 3], [0.0f32; 2]);
        if class.is(isa::PORTAL) {
            m.portal(props, slot, self.links);
            return Some(d);
        } else if has_model {
            match self.model(row) {
                Model::Placed(placed) => {
                    (frame.0, frame.1) = placed.reach(m.a);
                    // What the menu stand holds: the person of a Player
                    // Start, or a Prop's own Texture.
                    let shown = placed.wire.picture.and_then(|p| {
                        let name = match props.get("texture").filter(|v| v.truthy()) {
                            _ if start => fio_sim::entity_rows::start_picture(props).into(),
                            Some(own) => py_str(own).replace('\\', "/"),
                            None => return None,
                        };
                        let t = self.textures.as_deref_mut()?;
                        if t.lookup_path(&name).is_none() {
                            t.preload_paths([name.as_str()]);
                        }
                        Some((placed.part(p, m.a), t.lookup_path(&name)?))
                    });
                    if let Some(((off, half), id)) = shown {
                        m.push(BODY, shape::PICTURE, off, half, 0.0, 0.0, [1.0; 4]);
                        m.d.marks[BODY].last_mut().expect("pushed").tex = id;
                    }
                    m.d.model = Some(placed);
                }
                other => {
                    m.d.waiting = matches!(other, Model::Waiting);
                    frame.2 = [10.0; 2];
                    m.frame(
                        BODY,
                        [0.0; 3],
                        [0.0; 3],
                        10.0,
                        c8(200, 200, 200, 255),
                        1.0,
                        0,
                    );
                }
            }
        } else {
            m.radii(&class, props, self.previews.sight == Some(o));
            if class.is(isa::PATH_NODE) {
                frame.2 = [10.0; 2];
                m.push(
                    BODY,
                    shape::BOX,
                    [0.0; 3],
                    [0.0; 3],
                    0.0,
                    10.0,
                    c8(255, 128, 0, 255),
                );
                m.frame(BODY, [0.0; 3], [0.0; 3], 10.0, c8(200, 80, 0, 255), 1.0, 0);
                let name = props.get("name").map(py_str).unwrap_or_default();
                m.label(
                    name,
                    [255, 180, 80, 255],
                    true,
                    [0.0; 3],
                    [0.0; 2],
                    [14.0, 4.0],
                    ALL_VIEWS,
                );
            } else {
                let icon = icon_path(&class.name, props).and_then(|i| {
                    let t = self.textures.as_deref_mut()?;
                    if t.lookup_path(&i).is_none() {
                        t.preload_paths([i.as_str()]);
                    }
                    let id = t.lookup_path(&i)?;
                    let size = t.size_of(id);
                    if !self.icons.contains_key(&*i) {
                        self.icons.insert(i.into(), [size.0 as f64, size.1 as f64]);
                    }
                    Some((id, size))
                });
                match icon {
                    Some((id, (iw, ih))) => {
                        let k = 32.0 / iw.max(ih).max(1) as f32;
                        frame.2 = [iw as f32 * k * 0.5, ih as f32 * k * 0.5];
                        m.push(
                            BODY,
                            shape::SPRITE,
                            [0.0; 3],
                            [0.0; 3],
                            frame.2[0],
                            frame.2[1],
                            [1.0; 4],
                        );
                        m.d.marks[BODY].last_mut().expect("pushed").tex = id;
                    }
                    // Nothing to show it by: a dot in its kind's colour
                    // (Python draws nothing, and it cannot be found).
                    None => {
                        let c = crate::scene::thing_colour(&w.things.kind[row]);
                        frame.2 = [5.0; 2];
                        m.push(
                            BODY,
                            shape::BOX,
                            [0.0; 3],
                            [0.0; 3],
                            0.0,
                            4.5,
                            [c[0], c[1], c[2], 1.0],
                        );
                    }
                }
            }
        }
        // The name under it (`editor_label_lines`).
        if start || class.is(isa::MONSTER) {
            let name = props.get("name").filter(|v| v.truthy()).map(py_str);
            let primary = start && matches!(props.get("primary"), Some(Value::Bool(true)));
            let colour = if start {
                [0, 255, 255, 255]
            } else {
                [255, 100, 100, 255]
            };
            for (i, line) in name
                .into_iter()
                .chain(primary.then(|| "Primary".into()))
                .enumerate()
            {
                let down = frame.2[1] + (i as f32 + 1.0) * 1.35 * LABEL_POINTS_PX + 2.0;
                m.label(
                    line,
                    colour,
                    true,
                    frame.1,
                    [-1.0, 1.0],
                    [-frame.2[0], down],
                    ALL_VIEWS,
                );
                let l = m.d.labels.last_mut().expect("pushed");
                for a in 0..3 {
                    l.at[a] += frame.0[a] as f64;
                }
            }
        }
        if let Some(angle) = props
            .get("angle")
            .and_then(py_float)
            .filter(|a| a.is_finite())
        {
            let [x, z] = facing(&class.name, angle);
            let c = if start {
                c8(0, 255, 255, 255)
            } else {
                c8(255, 128, 0, 255)
            };
            let v = [(x * 35.0) as f32, 0.0, (z * 35.0) as f32];
            m.vector(v, c, 2.0, 8.0, 15.0, ALL_VIEWS);
        }
        // A LogicCamera's, up and down too, and out of its own picture.
        if class.is(isa::LOGIC_CAMERA) {
            let way = fio_sim::views::eye([0.0; 3], props).dir();
            let v = way.map(|k| (k * 64.0) as f32);
            m.vector(v, c8(255, 128, 0, 255), 2.0, 10.0, 36.0, ALL_VIEWS);
        }
        if m.selected {
            let (centre, half, px) = frame;
            // An icon's frame is its picture's, which need not be square.
            let k = Mark {
                a: std::array::from_fn(|i| m.a[i] + centre[i]),
                b: half,
                size: 2.0,
                extra: px[0] + 3.0,
                colour: c8(255, 255, 0, 255),
                kind: shape::FRAME | DOT | ALL_VIEWS,
                tex: ((px[1] + 3.0) * 16.0) as u32,
                ..Mark::default()
            };
            m.d.marks[OVER].push(k);
        }
        if class.is(isa::EFFECT) && m.selected && props.get("preview").is_some_and(Value::truthy) {
            m.effect_box(props);
        }
        Some(d)
    }

    fn model(&self, row: usize) -> Model {
        let row = self.table.row(self.world.things.handle(row));
        let (Some(models), Some(row)) = (self.models, row) else {
            return Model::None;
        };
        let Some(id) = models.model_of(self.table.model_recipe_id(row)) else {
            return Model::Waiting;
        };
        let Some(wire) = models.cache.wires[id as usize].clone() else {
            let loading = matches!(
                models.cache.models[id as usize],
                crate::models::Model::Loading
            );
            return if loading { Model::Waiting } else { Model::None };
        };
        let (b, p) = (self.table.model_base_matrix(row), self.table.pos(row));
        let at = [
            [b[0], b[1], b[2]],
            [b[4], b[5], b[6]],
            [b[8], b[9], b[10]],
            p.map(|v| v as f32),
        ];
        if at.iter().flatten().all(|v| v.is_finite()) {
            Model::Placed(Placed {
                model: id,
                at,
                wire,
            })
        } else {
            Model::None
        }
    }
}

enum Model {
    Placed(Placed),
    Waiting,
    None,
}

impl Placed {
    /// The box round it in the world: centre (from `from`), half extents.
    pub fn reach(&self, from: [f32; 3]) -> ([f32; 3], [f32; 3]) {
        let (lo, hi) = (self.wire.lo, self.wire.hi);
        let c = std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5);
        let h = std::array::from_fn(|i| (hi[i] - lo[i]) * 0.5);
        self.part([c, h], from)
    }

    /// The same of a part of it, given in the model's own space.
    fn part(&self, [c, h]: [[f32; 3]; 2], from: [f32; 3]) -> ([f32; 3], [f32; 3]) {
        let m = &self.at;
        let centre = |a: usize| (0..3).map(|i| m[i][a] * c[i]).sum::<f32>() + m[3][a] - from[a];
        let half = |a: usize| (0..3).map(|i| (m[i][a] * h[i]).abs()).sum::<f32>();
        (
            [centre(0), centre(1), centre(2)],
            [half(0), half(1), half(2)],
        )
    }
}

/// `str` of a number as Python formats it in the labels (`300`, `12.5`).
fn py_num(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// One entity's marks being made.
struct Drawing<'a> {
    d: &'a mut Derived,
    a: [f32; 3],
    at: [f64; 3],
    selected: bool,
}

impl Drawing<'_> {
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        layer: usize,
        kind: u32,
        off: [f32; 3],
        b: [f32; 3],
        size: f32,
        extra: f32,
        colour: [f32; 4],
    ) {
        let kind = if kind & ALL_VIEWS == 0 {
            kind | ALL_VIEWS
        } else {
            kind
        };
        let a = std::array::from_fn(|i| self.a[i] + off[i]);
        self.d.marks[layer].push(Mark {
            a,
            b,
            size,
            extra,
            colour,
            kind,
            ..Mark::default()
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn frame(
        &mut self,
        layer: usize,
        off: [f32; 3],
        half: [f32; 3],
        px: f32,
        c: [f32; 4],
        width: f32,
        pen: u32,
    ) {
        self.push(layer, shape::FRAME | pen, off, half, width, px, c);
        self.d.marks[layer].last_mut().expect("pushed").tex = (px * 16.0) as u32;
    }

    fn vector(&mut self, v: [f32; 3], c: [f32; 4], width: f32, head: f32, least: f32, views: u32) {
        self.push(BODY, shape::VECTOR | views, [0.0; 3], v, width, least, c);
        self.push(
            BODY,
            shape::VECTOR_HEAD | views,
            [0.0; 3],
            v,
            head,
            least,
            c,
        );
    }

    fn circle(&mut self, r: f64, fill: [f32; 4], edge: [f32; 4], pen: u32) {
        let b = [r as f32, 0.0, 0.0];
        self.push(UNDER, shape::DISC, [0.0; 3], b, 0.0, 0.0, fill);
        self.push(UNDER, shape::RING | pen, [0.0; 3], b, 1.0, 0.0, edge);
    }

    fn radius_label(&mut self, r: f64, text: String, colour: [u8; 4]) {
        self.label(
            text,
            colour,
            false,
            [r as f32; 3],
            [1.0, 0.0],
            [4.0, 4.0],
            ALL_VIEWS,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn label(
        &mut self,
        text: String,
        colour: [u8; 4],
        bold: bool,
        half: [f32; 3],
        side: [f32; 2],
        px: [f32; 2],
        views: u32,
    ) {
        if !text.is_empty() {
            self.d.labels.push(Label {
                at: self.at,
                half,
                side,
                px,
                text: text.into(),
                colour,
                bold,
                views,
            });
        }
    }

    /// The radius a Light, a Speaker, a probe, a navigation node or a
    /// Monster's sight shows.
    fn radii(&mut self, class: &ClassFacts, p: &Map, sight: bool) {
        let on = |default| {
            if p.get("show_radius").is_some() {
                shown(p, "show_radius")
            } else {
                default
            }
        };
        let probe = class.is(isa::PROBE);
        let default = match &*class.name {
            "Speaker" => Some([255.0, 255.0, 0.0]),
            _ if probe => Some([120.0, 200.0, 255.0]),
            _ if class.is(isa::LIGHT) => Some([255.0; 3]),
            // (Python has the property and draws nothing for it.)
            "LevelChanger" => Some([92.0, 200.0, 160.0]),
            _ => None,
        };
        if let Some(default) = default.filter(|_| on(probe)) {
            let mut c = vec3(p.get("colour"), default);
            if c.iter().all(|v| *v <= 1.0) {
                c = c.map(|v| v * 255.0);
            }
            let c = c.map(|v| (v / 255.0).clamp(0.0, 1.0) as f32);
            let r = num(p, "radius", 512.0).max(if probe { 16.0 } else { 0.0 });
            // `QColor.darker(120)`, and seen on the views' dark ground.
            self.circle(
                r,
                [c[0], c[1], c[2], 60.0 / 255.0],
                [c[0] / 1.2, c[1] / 1.2, c[2] / 1.2, 0.6],
                0,
            );
        }
        if class.is(isa::PATH_NODE) && on(false) {
            let r = num(p, "radius", 256.0);
            self.circle(r, c8(38, 166, 154, 30), c8(38, 166, 154, 220), DASH);
            let who = p
                .get("affects_type")
                .map(py_str)
                .unwrap_or_default()
                .to_lowercase();
            let who = match py_strip(&who) {
                w @ ("human" | "flying") => w,
                _ => "both",
            };
            self.radius_label(r, format!("{} u  [{who}]", r as i64), [77, 208, 196, 255]);
        }
        if class.is(isa::MONSTER) && sight {
            let r = num(p, "sight", 300.0);
            self.circle(r, c8(255, 80, 40, 25), c8(255, 100, 40, 200), DASH);
            self.radius_label(r, format!("{} u", py_num(r)), [255, 140, 80, 255]);
        }
    }

    /// `_draw_portal_gizmo`, and the 3D view's outline
    /// (`draw_portal_wireframes`).
    fn portal(&mut self, p: &Map, slot: u32, links: &Links) {
        let name = p.get("name").map(py_str).unwrap_or_default();
        let target = p.get("portal_target").map(py_str).unwrap_or_default();
        let linked = links.has_portal(&target, slot);
        // One end of a pair orange, the other green (`portal_pair_colour`).
        let rgb: [u8; 3] = match linked {
            false => [220, 60, 60],
            true if name <= target => [240, 128, 0],
            true => [92, 200, 160],
        };
        let on = active(p);
        let c = |a: u8| c8(rgb[0], rgb[1], rgb[2], a);
        let (line, dim) = (c(if on { 230 } else { 150 }), c(if on { 80 } else { 40 }));
        let pen = if on { 0 } else { DASH };
        let light = rgb.map(|v| ((v as f32 * 1.5) as u32).min(255) as u8);
        let text = [light[0], light[1], light[2], 255];
        let rotation = match p.get("rotation") {
            Some(Value::Array(a)) => std::array::from_fn(|i| {
                a.get(i)
                    .and_then(py_float)
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0)
            }),
            _ => [0.0; 3],
        };
        let (width, height) = (
            num(p, "width", 128.0).max(16.0),
            num(p, "height", 256.0).max(16.0),
        );
        let basis = fio_sim::portals::basis_from_rotation(rotation);
        let [right, up, normal] = basis;
        // Above: the aperture edge on, and the way it faces. A floor or
        // ceiling portal (pitched) shows its whole outline.
        let w2 = width / 2.0;
        let r = right.map(|v| (v * w2) as f32);
        let u = up.map(|v| (v * height / 2.0) as f32);
        let at = |su: f32, sv: f32| -> [f32; 3] {
            std::array::from_fn(|i| self.a[i] + r[i] * su + u[i] * sv)
        };
        let corner = [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)];
        let flat = up[1].abs() < 0.999;
        let mark = |kind: u32, a, b, size, extra, colour| Mark {
            a,
            b,
            size,
            extra,
            colour,
            kind,
            ..Mark::default()
        };
        if flat {
            for i in 0..4 {
                self.d.marks[BODY].push(mark(
                    shape::LINE | pen | TOP,
                    corner[i],
                    corner[(i + 1) % 4],
                    2.0,
                    0.0,
                    line,
                ));
            }
        } else {
            self.d.marks[BODY].push(mark(
                shape::LINE | pen | TOP,
                at(-1.0, 0.0),
                at(1.0, 0.0),
                3.0,
                0.0,
                line,
            ));
        }
        let n = normal.map(|v| v as f32);
        self.vector(n, line, 2.0, 8.0, 24.0, TOP);
        let side = right.map(|v| (v * w2) as f32);
        self.label(
            name.clone(),
            text,
            false,
            [0.0; 3],
            [0.0; 2],
            [5.0, 4.0],
            TOP,
        );
        if let Some(l) = self.d.labels.last_mut().filter(|_| !name.is_empty()) {
            for a in 0..3 {
                l.at[a] += side[a] as f64;
            }
        }
        // Front and side: its projected box.
        for (view, axis) in [(VIEWS[1], 0), (VIEWS[2], 2)] {
            let mut half = [0.0f32; 3];
            half[axis] = (r[axis].abs() + u[axis].abs()).max(4.0);
            half[1] = (r[1].abs() + u[1].abs()).max(4.0);
            self.push(UNDER, shape::BOX | view, [0.0; 3], half, 0.0, 0.0, dim);
            self.push(
                BODY,
                shape::FRAME | pen | view,
                [0.0; 3],
                half,
                2.0,
                0.0,
                line,
            );
            self.label(
                name.clone(),
                text,
                false,
                half,
                [1.0, -1.0],
                [4.0, 12.0],
                view,
            );
        }
        let white = c8(255, 255, 255, 230);
        self.push(OVER, shape::DIAMOND, [0.0; 3], [0.0; 3], 0.0, 7.5, white);
        self.push(
            OVER,
            shape::DIAMOND,
            [0.0; 3],
            [0.0; 3],
            0.0,
            5.5,
            [line[0], line[1], line[2], 1.0],
        );
        self.push(OVER, shape::CROSS, [0.0; 3], [0.0; 3], 1.0, 3.0, white);
        if self.selected {
            let half = std::array::from_fn(|i| r[i].abs() + u[i].abs());
            self.frame(OVER, [0.0; 3], half, 8.0, c8(255, 255, 0, 255), 2.0, DOT);
        }
        // In the 3D view: its edge and its normal; dashed with its rim off
        // (Python leaves that one out, and nothing shows where it is).
        {
            let rim = p.get("show_rim").is_none_or(Value::truthy);
            let dash = if rim { [0.0; 2] } else { [8.0, 5.0] };
            let own = vec3(p.get("color"), [255.0; 3]).map(|v| (v / 255.0).clamp(0.0, 1.0) as f32);
            let dim = if on { 1.0 } else { 0.4 };
            let c = if linked {
                own.map(|v| v * dim)
            } else {
                [0.86, 0.24, 0.24]
            };
            let tip = std::array::from_fn(|i| self.a[i] + n[i] * (width * 0.4) as f32);
            let line = |a, b, c: [f32; 3]| Line3 {
                a,
                b,
                width: 1.5,
                colour: [c[0], c[1], c[2], 1.0],
                dash,
                ..Line3::default()
            };
            for i in 0..4 {
                self.d.hidden.push(line(corner[i], corner[(i + 1) % 4], c));
            }
            self.d.hidden.push(Line3 {
                head: 9.0,
                ..line(self.a, tip, c.map(|v| (v * 1.6).min(1.0)))
            });
        }
    }

    /// `draw_light_volumes`, and `view_light_volumes.paint`: the box in its
    /// light's colour and where the light comes from.
    fn light_volume(&mut self, p: &Map) {
        let half = vec3(p.get("volume_size"), [256.0; 3]).map(|v| (v.abs().max(8.0) / 2.0) as f32);
        let off = vec3(p.get("source_offset"), [0.0; 3]).map(|v| v as f32);
        let c = vec3(p.get("colour"), [255.0; 3]).map(|v| (v / 255.0).clamp(0.0, 1.0) as f32);
        let a = |v: f32| [c[0], c[1], c[2], v];
        let sel = self.selected;
        let yellow = c8(255, 220, 0, 255);
        let (width, mut pen) = if sel { (1.5, 0) } else { (1.0, DASH) };
        let edge = a(if sel { 1.0 } else { 0.7 });
        let turned = vec3(p.get("rotation"), [0.0; 3])[1] % 360.0 != 0.0;
        let mut round = half;
        if turned {
            // Its own four sides from above; else the box round it.
            let at = |x: f32, z: f32| {
                let to = fio_editor::pick::light_volume_place([x, 0.0, z].map(f64::from), p);
                std::array::from_fn(|i| self.a[i] + to[i] as f32)
            };
            let [x, _, z] = half;
            let corners: [[f32; 3]; 4] = [at(-x, -z), at(x, -z), at(x, z), at(-x, z)];
            for i in 0..4 {
                self.d.marks[OVER].push(Mark {
                    a: corners[i],
                    b: corners[(i + 1) % 4],
                    size: width,
                    colour: edge,
                    kind: shape::LINE | pen | TOP,
                    ..Mark::default()
                });
            }
            round = fio_editor::pick::light_volume_bounds([0.0; 3], p)
                .1
                .map(|v| v as f32);
            pen |= VIEWS[1] | VIEWS[2];
        }
        self.frame(OVER, [0.0; 3], round, 0.0, edge, width, pen);
        let source: [f32; 3] = std::array::from_fn(|i| self.a[i] + off[i]);
        if sel {
            self.d.marks[OVER].push(Mark {
                a: self.a,
                b: source,
                size: 1.0,
                colour: yellow,
                kind: shape::LINE | DOT | ALL_VIEWS,
                ..Mark::default()
            });
            self.push(OVER, shape::DISC, off, [0.0; 3], 0.0, 6.0, yellow);
            self.push(
                OVER,
                shape::CROSS,
                off,
                [0.0; 3],
                1.0,
                6.0,
                c8(0, 0, 0, 255),
            );
        } else {
            self.push(OVER, shape::DISC, off, [0.0; 3], 0.0, 4.5, a(0.35));
            self.push(OVER, shape::RING, off, [0.0; 3], 1.0, 4.5, a(0.8));
        }
        // The 3D view's, over everything.
        let l = Line3 {
            width: if sel { 1.6 } else { 1.0 },
            colour: a(if sel { 1.0 } else { 150.0 / 255.0 }),
            dash: if sel { [0.0; 2] } else { [-4.0, -2.0] },
            ..Line3::default()
        };
        for (x, y) in box_edges(self.a, half) {
            self.d.over.push(Line3 { a: x, b: y, ..l });
        }
        if sel {
            self.d.over.push(Line3 {
                a: self.a,
                b: source,
                width: 1.0,
                colour: yellow,
                dash: [-1.0, -2.0],
                ..Line3::default()
            });
        }
        let disc = |r: f32, colour| Line3 {
            a: source,
            b: source,
            width: r,
            colour,
            disc: 1.0,
            ..Line3::default()
        };
        if sel {
            self.d
                .over
                .extend([disc(7.0, [0.0, 0.0, 0.0, 1.0]), disc(6.0, yellow)]);
        } else {
            self.d.over.extend([disc(5.5, a(0.45)), disc(4.5, a(0.35))]);
        }
    }

    /// `draw_effect_billboard_aabb`: a selected, previewed Effect's box.
    fn effect_box(&mut self, p: &Map) {
        // An explosion's box at its tenth frame, as big as it gets there.
        let t: f64 = (10.0 - 0.5) / 16.0;
        let grown = match p.get("effect_type").map(py_str) {
            Some(k) if k.to_uppercase() == "EXPLOSION" => 1.0 + 2.0 * t * t * (3.0 - 2.0 * t),
            _ => 1.0,
        };
        let half = [("width", 32.0), ("height", 24.0)]
            .map(|(k, d)| (num(p, k, d).max(0.01) * grown / 2.0) as f32);
        for (a, b) in box_edges(self.a, [half[0], half[1], half[0]]) {
            self.d.over.push(Line3 {
                a,
                b,
                width: 1.5,
                colour: c8(255, 140, 0, 255),
                dash: [8.0, 5.0],
                ..Line3::default()
            });
        }
    }
}

/// A box's twelve edges.
pub fn box_edges(c: [f32; 3], half: [f32; 3]) -> Vec<([f32; 3], [f32; 3])> {
    let corner = |i: usize| -> [f32; 3] {
        std::array::from_fn(|a| c[a] + if i & (4 >> a) != 0 { half[a] } else { -half[a] })
    };
    (0..8usize)
        .flat_map(|a| {
            (a + 1..8)
                .filter(move |b| (a ^ b).count_ones() == 1)
                .map(move |b| (a, b))
        })
        .map(|(a, b)| (corner(a), corner(b)))
        .collect()
}
