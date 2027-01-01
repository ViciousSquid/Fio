//! The editor's drawn scene over the one World, kept as dense GPU-ready
//! pools: the 3D triangles, and for each 2D view (Top, Front, Side) the
//! brush silhouette fills and the outline/marker segments. This is the
//! Python editor's shape — a thin driver over dense tables — with the tables
//! mirrored on the GPU: every frame draws the pools as they are; only objects
//! the World's change journals name (edits, undo/redo, Play's runtime
//! writes) are re-derived, and only their sub-ranges are re-uploaded. What
//! the 3D view tells an object apart by (its selection's tint, whether it is
//! shown, where Play has moved it) is in its own row of a table
//! (`mesh_table`), so a change of those writes that row and no triangles.
//! GPU-free: tested headless (`tests/scene.rs`).
//!
//! Pool layout: each object owns a fixed span per pool; when it changes and
//! still fits, it is rewritten in place (the unused tail becomes null
//! elements: degenerate triangles, zero-width segments); otherwise its span
//! is retired and it takes a place among the retired (`holes`), or is
//! appended. A retired span of the 2D pools is nulled; the 3D tables' says in
//! the object's row that it is not shown, and is written over later. When retired elements exceed half the pools, everything is laid
//! out again tightly (a full upload). What is stored here and why:
//! DATA_LAYOUT.md, "The Scene's storage".

use crate::holes::Holes;
use crate::mapview::brush_mesh;
use crate::mesh_table::{self, Corner, FaceRow, Mesh, ObjectRow, Tables, POSE_ROWS};
use crate::sprites::Figure;
use crate::trails::{Flyer, Who};
use fio_editor::ViewKind;
use fio_geometry::{brush, faces};
use fio_json::{Map, Value};
use fio_physics::inputs::{Following, Moved};
use fio_sim::play_camera::Body;
use fio_world::change_log::ChangeLog;
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::spatial;
use fio_world::store::brush_flags as bf;
use fio_world::{ObjectRef, World};
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

/// Highlight colour for selected objects in the 3D view (Classic orange).
pub const SELECTED: [f32; 3] = [1.0, 0.55, 0.1];
/// The Python 2D view's highlighted pen (`QColor(255, 255, 0)`, width 2).
pub const SELECTED_2D: [f32; 4] = [1.0, 1.0, 0.0, 1.0];

/// 3D: position, normal, colour, face bits, UV, texture layer
/// (`mapview::Vertex`): a corner as it is derived, and as the tables draw it.
pub type Vertex = crate::mapview::Vertex;
/// 2D fill vertex: view-axis position, RGBA (straight alpha).
pub type Fill = [f32; 6];
/// 2D segment instance: a (view axes), b, RGBA, width in pixels. A segment
/// with a == b is a square marker of side `width`; width 0 draws nothing.
pub type Seg = [f32; 9];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Span {
    start: u32,
    cap: u32,
}

/// One dense GPU-mirrored array with per-object spans.
pub struct Pool<T> {
    pub data: Vec<T>,
    dirty: Vec<Range<usize>>,
    full: bool,
    retired: usize,
    /// Where the retired elements are, to be used again.
    free: Holes,
    null: T,
}

/// What changed in a pool since its last upload.
#[derive(Debug, PartialEq)]
pub enum Uploads {
    None,
    Full,
    Ranges(Vec<Range<usize>>),
}

impl<T: Copy> Pool<T> {
    pub(crate) fn new(null: T) -> Self {
        Pool {
            data: Vec::new(),
            dirty: Vec::new(),
            full: true,
            retired: 0,
            free: Default::default(),
            null,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.data.clear();
        self.dirty.clear();
        self.retired = 0;
        self.free.clear();
        self.full = true;
    }

    fn mark(&mut self, r: Range<usize>) {
        if !self.full && !r.is_empty() {
            self.dirty.push(r);
        }
    }

    pub(crate) fn retire(&mut self, s: Span) {
        let r = s.start as usize..(s.start + s.cap) as usize;
        let null = self.null;
        self.data[r.clone()].fill(null);
        self.leave(s);
        self.mark(r);
    }

    /// `s` is free to be used again, and holds what it holds until then:
    /// nothing reads it.
    fn leave(&mut self, s: Span) {
        self.retired += s.cap as usize;
        self.free.give(s.start, s.cap);
    }

    /// Write `src` (mapped) into `span` if it fits, else into retired
    /// elements, else into new ones.
    pub(crate) fn place<S>(
        &mut self,
        span: Option<Span>,
        src: &[S],
        map: impl Fn(&S) -> T,
    ) -> Option<Span> {
        let n = src.len();
        if n == 0 {
            if let Some(s) = span {
                self.retire(s);
            }
            return None;
        }
        let s = match span {
            Some(s) if n <= s.cap as usize => s,
            old => {
                if let Some(o) = old {
                    self.retire(o);
                }
                let cap = n as u32;
                match self.free.take(cap) {
                    Some(start) => {
                        self.retired -= n;
                        Span { start, cap }
                    }
                    None => {
                        let start = self.data.len() as u32;
                        self.data.resize(self.data.len() + n, self.null);
                        Span { start, cap }
                    }
                }
            }
        };
        let (a, cap) = (s.start as usize, s.cap as usize);
        for (d, v) in self.data[a..a + n].iter_mut().zip(src) {
            *d = map(v);
        }
        let null = self.null;
        self.data[a + n..a + cap].fill(null);
        self.mark(a..a + cap);
        Some(s)
    }

    /// What to upload since the last call (merged, sorted ranges).
    pub fn take_uploads(&mut self) -> Uploads {
        if std::mem::take(&mut self.full) {
            self.dirty.clear();
            return Uploads::Full;
        }
        if self.dirty.is_empty() {
            return Uploads::None;
        }
        let mut r = std::mem::take(&mut self.dirty);
        r.sort_by_key(|x| x.start);
        let mut out: Vec<Range<usize>> = Vec::with_capacity(r.len());
        for x in r {
            match out.last_mut() {
                Some(l) if x.start <= l.end => l.end = l.end.max(x.end),
                _ => out.push(x),
            }
        }
        Uploads::Ranges(out)
    }
}

/// A brush's item derived apart from the scene, and its geometry's bounds.
type Derived = (Item, ([f64; 3], [f64; 3]));

/// Which of a brush's items is right as it is ([`Scene::held`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    Drawn,
    Shown,
}

/// Brushes from which they are derived on every core.
const DERIVE_PARALLEL_MIN: usize = 64;

/// How a cached 2D segment reacts to selection.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// A brush outline: the highlighted pen when selected.
    Outline,
}

/// A brush's 2D description (`type_labels`): its text, its silhouette in
/// each view (world, view axes) and, for a mover or door, the way it
/// travels on each view's screen (degrees clockwise from the right).
#[derive(Clone, Debug, PartialEq)]
pub struct Label2D {
    pub text: Box<str>,
    pub hulls: [Vec<[f32; 2]>; VIEWS],
    pub motion: [Option<f32>; VIEWS],
    /// The way it pulls, or its dolly zoom's walk runs.
    pub directions: Vec<crate::type_labels::DirectionMark>,
}

/// A tagged object, for the circle the 2D views draw on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tag2D {
    /// A brush's bounds; an entity's place, twice.
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    pub colour: [u8; 3],
    pub thing: bool,
}

fn caster_bytes(c: &crate::shadow_maps::Caster) -> usize {
    c.tris.capacity() * 12 + c.picture.capacity() * 24
}

/// The colour of the tag a record keeps under `key`.
pub fn tag_of(rec: &Map, key: &str) -> Option<[u8; 3]> {
    rec.get(key)
        .and_then(Value::as_str)
        .and_then(crate::hierarchy_menu::tag_colour)
}

/// Set in the slot by which a cable's shadow caster goes among the brushes'
/// ([`Scene::shadow_casters`]); the rest is the slot of the node it starts
/// from.
pub const CABLE_CASTER: u32 = 1 << 31;

/// A cable's line in the 2D views.
const CABLE_2D: [f32; 4] = [0.75, 0.75, 0.75, 1.0];

const VIEWS: usize = 3;
const SPANS: usize = 1 + 3 * VIEWS;

struct Item {
    gen: u32,
    selected: bool,
    /// The view-filter group (`filters::group`), derived with the geometry.
    group: u8,
    /// Left out by the view filters: its spans hold nothing.
    filtered: bool,
    /// While editing: its sections are all switched off ([`crate::sections`]),
    /// which hides it as a filter does. In a match: it is live for the others
    /// alone ([`Scene::bubble`]).
    off: bool,
    /// While editing, switched off by the streaming: not in the 3D view
    /// ([`Pools::on_3d`]), and in the 2D views as ever
    /// ([`Scene::set_editing`]).
    parked: bool,
    /// A brush whose drawn faces are all nodraw: Filter > Nodraw hides it
    /// everywhere (it has nothing else to show).
    all_nodraw: bool,
    /// Made while it was parked, without what only the 3D view shows of it
    /// (`mesh`, `caster`): derived again when it is switched on.
    flat: bool,
    /// The object's UUID (a visgroup holds these) and where it is: a
    /// brush's derived bounds, an entity's position twice (the cordon).
    id: Box<str>,
    lo: [f64; 3],
    hi: [f64; 3],
    /// Has a mirror face, and its own Fade Distance (`mirror_views`).
    mirror: Option<Option<f64>>,
    /// Its triangles as derived, until they are first written
    /// ([`Pools::write`]): from then on the 3D tables alone hold them.
    mesh: Option<Mesh>,
    /// Its colour in the 3D view, untinted.
    colour: [f32; 3],
    /// Untinted derived data.
    fill: [Vec<Fill>; VIEWS],
    segs: [Vec<(Seg, Role)>; VIEWS],
    /// A door's, mover's, trigger's (...) description for the 2D views
    /// (`type_labels`), derived with the brush.
    label: Option<Box<Label2D>>,
    /// Its tag's colour (`hierarchy_menu::TAG_KEY`), while it is drawn.
    tag: Option<[u8; 3]>,
    /// A brush Play may move (a mover, a door, a brush made prop_physics:
    /// `brush_table`'s dynamic rows): the authored centre its runtime
    /// transform carries it from (`placed_box`); its corners stay authored.
    home: Option<[f64; 3]>,
    /// Its faces, its row and its runtime transform's in the 3D tables.
    faces: Option<Span>,
    object: Option<Span>,
    pose: Option<Span>,
    /// Spans: tris, then fill per view, segs per view, overlay per view.
    spans: [Option<Span>; SPANS],
    /// How many corners it has in `spans[0]`.
    corners: u32,
    /// Where those of a brush that is shown begin and how many they are, as
    /// [`Pools::brush_chunks`] has it.
    laid: Option<[u32; 2]>,
    /// It is a brush's.
    brush: bool,
    /// A brush's shadow caster (`shadow_maps::caster_of`), derived with
    /// its geometry.
    caster: Option<std::sync::Arc<crate::shadow_maps::Caster>>,
    /// The colour of its sides, while the console's `radiosity` is on.
    skin: Option<std::sync::Arc<crate::radiosity::Skin>>,
    /// In Play, `caster` where the brush's runtime transform has carried it.
    posed_caster: Option<std::sync::Arc<crate::shadow_maps::Caster>>,
    /// The runtime transform `pose` and `posed_caster` are at (`None`: as
    /// authored).
    posed_at: Option<fio_geometry::placement::Runtime>,
    /// What a brush's item was derived from: `BrushStore::content` and its
    /// flags. `None`: derive it again whatever they are.
    made_of: Option<(u32, u16)>,
    /// A hidden brush's item as it was while it showed: streaming hides and
    /// shows a cell's brushes as a player walks by, and their geometry is
    /// what it was. Its triangles keep their place in the 3D tables, its row
    /// there saying that they are not shown.
    shown: Option<Box<Item>>,
    /// Where the corners of `shown` were when it was given up, as the brush
    /// went to the disk: they may be there still ([`Pools::again`]).
    left: Option<Span>,
}

impl Item {
    /// Whether it has triangles to be written.
    fn is_solid(&self) -> bool {
        self.mesh.as_ref().is_some_and(|m| !m.corners.is_empty())
    }
}

/// What a brush no longer has in the 3D tables, by where its corners start.
/// They are free to be written over; until the last of them is, they name
/// its faces, and those its row, which says that nothing is shown.
#[derive(Clone, Copy, Debug)]
struct Left {
    corners: u32,
    faces: Span,
    object: Span,
}

impl Item {
    /// Its triangles as they were derived, read back from `tables`.
    fn written(&self, tables: Tables<'_>) -> Option<Mesh> {
        let (c, f, _) = (self.spans[0]?, self.faces?, self.object?);
        let of = |s: Span| s.start as usize..(s.start + s.cap) as usize;
        // (Short of what its spans hold more than it.)
        let mut m = Mesh {
            corners: tables.corners[of(c)].to_vec(),
            faces: Vec::new(),
            colour: self.colour,
        };
        m.corners.retain(|c| c.face != 0);
        let last = m.corners.iter().map(|c| c.face - f.start).max();
        m.corners.iter_mut().for_each(|c| c.face -= f.start);
        let n = last.map_or(0, |l| l as usize + 1);
        m.faces.extend(&tables.faces[of(f)][..n]);
        Some(m)
    }

    /// Its sides' colours worked out from its triangles as derived, if it
    /// casts and has none.
    fn wear_skin(&mut self, mesh: Option<&Mesh>) {
        if let (None, true, Some(m)) = (&self.skin, self.caster.is_some(), mesh) {
            self.skin = crate::radiosity::skin_of(&m.authored()).map(std::sync::Arc::new);
        }
    }

    /// Have its caster throw the shadow of the pictures it is drawn with
    /// (`Caster::picture`), if one of them has holes and all are known: by
    /// its triangles as derived, `mesh` or those it still has. Whether it
    /// does from now on.
    fn cut_out(&mut self, mesh: Option<&Mesh>, t: Option<&crate::textures::Textures>) -> bool {
        let (Some(caster), Some(m), Some(t)) = (&mut self.caster, mesh.or(self.mesh.as_ref()), t)
        else {
            return false;
        };
        let mut holes = false;
        for f in m.faces.iter().filter(|f| !f.is_nodraw()) {
            match t.holes(f.texture()) {
                Some(some) => holes |= some,
                None => return false,
            }
        }
        if holes {
            let corner = |c: &Corner| {
                let f = &m.faces[c.face as usize];
                (!f.is_nodraw()).then(|| crate::shadow_maps::PictureCorner {
                    pos: c.pos,
                    uv: c.uv,
                    tex: f.texture(),
                })
            };
            let picture = m.corners.iter().filter_map(corner).collect();
            std::sync::Arc::make_mut(caster).picture = picture;
        }
        holes
    }
}

/// The pools, apart from the item tables so an item can be written while
/// its table is borrowed.
pub struct Pools {
    /// The 3D tables (`mesh_table`): the corners of every triangle, then the
    /// faces' rows and the objects' that they are read through.
    pub tris: Pool<Corner>,
    pub faces: Pool<FaceRow>,
    pub objects: Pool<ObjectRow>,
    left: std::collections::BTreeMap<u32, Left>,
    /// Corners whose object has been shown, hidden or moved since the last
    /// [`Pools::take_turned`]: not written, but drawn elsewhere or not at all.
    turned: Vec<Range<usize>>,
    /// Which brushes the chunks that the card culls are of, by their
    /// triangles that are shown.
    pub brush_chunks: crate::cull::BrushChunks,
    pub fills: [Pool<Fill>; VIEWS],
    pub segs: [Pool<Seg>; VIEWS],
    /// The selected objects' outlines again, drawn last so a selection is
    /// never hidden under the brushes drawn after it.
    pub overlay: [Pool<Seg>; VIEWS],
    /// A selected object is not tinted in the 3D view
    /// (`[Display] sync_selection` off).
    plain: bool,
}

impl Pools {
    fn new() -> Self {
        let mut pools = Pools {
            tris: Pool::new(Corner::default()),
            faces: Pool::new(FaceRow::default()),
            objects: Pool::new([0; 4]),
            left: Default::default(),
            turned: Vec::new(),
            brush_chunks: Default::default(),
            fills: std::array::from_fn(|_| Pool::new([0.0; 6])),
            segs: std::array::from_fn(|_| Pool::new([0.0; 9])),
            overlay: std::array::from_fn(|_| Pool::new([0.0; 9])),
            plain: false,
        };
        pools.clear_3d();
        pools
    }
    fn clear(&mut self) {
        self.clear_3d();
        self.clear_2d();
    }
    fn clear_3d(&mut self) {
        self.tris.clear();
        self.faces.clear();
        self.objects.clear();
        self.left.clear();
        self.turned.clear();
        self.brush_chunks.clear();
        // Nothing's rows: what a corner past a brush's last is read through.
        self.faces.data.push(FaceRow::default());
        self.objects.data.push([0; 4]);
    }
    fn clear_2d(&mut self) {
        self.fills.iter_mut().for_each(Pool::clear);
        self.segs.iter_mut().for_each(Pool::clear);
        self.overlay.iter_mut().for_each(Pool::clear);
    }
    /// (retired, held) of the 3D tables.
    fn held_3d(&self) -> (usize, usize) {
        (
            self.tris.retired + self.faces.retired + self.objects.retired,
            self.tris.data.len() + self.faces.data.len() + self.objects.data.len(),
        )
    }
    /// The same of the 2D views' pools.
    fn held_2d(&self) -> (usize, usize) {
        let (mut r, mut n) = (0, 0);
        for p in &self.fills {
            r += p.retired;
            n += p.data.len();
        }
        for p in self.segs.iter().chain(&self.overlay) {
            r += p.retired;
            n += p.data.len();
        }
        (r, n)
    }
    /// (table, elements, bytes, retired elements) for Debug Tables.
    pub fn stats(&self) -> Vec<(String, usize, usize, usize)> {
        fn row<T>(name: String, p: &Pool<T>) -> (String, usize, usize, usize) {
            (
                name,
                p.data.len(),
                p.data.len() * std::mem::size_of::<T>(),
                p.retired,
            )
        }
        let names = ["top", "front", "side"];
        let mut out = vec![
            row("3d.triangles".into(), &self.tris),
            row("3d.faces".into(), &self.faces),
            row("3d.objects".into(), &self.objects),
        ];
        for v in 0..VIEWS {
            out.push(row(format!("{}.fills", names[v]), &self.fills[v]));
            out.push(row(format!("{}.segments", names[v]), &self.segs[v]));
            out.push(row(format!("{}.overlay", names[v]), &self.overlay[v]));
        }
        out
    }
    /// The 3D tables, to read.
    pub fn tables(&self) -> Tables<'_> {
        Tables {
            corners: &self.tris.data,
            faces: &self.faces.data,
            objects: &self.objects.data,
        }
    }
    /// The corners drawn elsewhere since the last call, or no more, or
    /// again, without having been written.
    pub fn take_turned(&mut self) -> Vec<Range<usize>> {
        std::mem::take(&mut self.turned)
    }
    /// `it` is gone from the 3D view: its row says so, and nothing else is
    /// written.
    fn drop_3d(&mut self, it: &Item) {
        self.write_row(it, false);
        if let Some([at, n]) = it.laid {
            self.brush_chunks.remove(at, n);
        }
        if let Some(s) = it.pose {
            self.objects.leave(s);
        }
        if let (Some(s), Some(faces), Some(object)) = (it.spans[0], it.faces, it.object) {
            self.tris.leave(s);
            // (Not theirs to be used again yet.)
            self.faces.retired += faces.cap as usize;
            self.objects.retired += object.cap as usize;
            let corners = s.cap;
            let left = Left {
                corners,
                faces,
                object,
            };
            self.left.insert(s.start, left);
        }
        if let Some(kept) = &it.shown {
            self.drop_3d(kept);
        }
    }
    /// The corners `s` are written over: the faces and the row of those that
    /// have none left are free too.
    fn write_over(&mut self, s: Span) {
        let end = s.start + s.cap;
        while let Some((&at, &l)) = self.left.range(s.start..end).next() {
            self.left.remove(&at);
            if at + l.corners > end {
                let corners = at + l.corners - end;
                self.left.insert(end, Left { corners, ..l });
                break;
            }
            self.faces.retired -= l.faces.cap as usize;
            self.objects.retired -= l.object.cap as usize;
            self.faces.leave(l.faces);
            self.objects.leave(l.object);
        }
    }
    /// Give `it` what it left in the 3D tables, if all of it is there and is
    /// what `m` would write.
    fn again(&mut self, it: &mut Item, m: &Mesh) -> bool {
        let Some(s) = it.left.take().filter(|s| s.cap as usize == m.corners.len()) else {
            return false;
        };
        let Some(&l) = self.left.get(&s.start).filter(|l| l.corners == s.cap) else {
            return false;
        };
        let (at, first) = (s.start as usize, l.faces.start as usize);
        let object = l.object.start;
        let there = &self.tris.data[at..at + m.corners.len()];
        let faces = &self.faces.data[first..first + l.faces.cap as usize];
        let same = m.corners.iter().zip(there).all(|(c, t)| {
            let face = l.faces.start + c.face;
            *t == Corner { face, ..*c }
        });
        let alike = |(f, t): (&FaceRow, &FaceRow)| *t == FaceRow { object, ..*f };
        let same = same && faces.len() == m.faces.len() && m.faces.iter().zip(faces).all(alike);
        if !same || !self.tris.free.take_at(s.start, s.cap) {
            return false;
        }
        self.left.remove(&s.start);
        self.tris.retired -= s.cap as usize;
        self.faces.retired -= l.faces.cap as usize;
        self.objects.retired -= l.object.cap as usize;
        (it.spans[0], it.faces, it.object) = (Some(s), Some(l.faces), Some(l.object));
        true
    }
    fn drop_item(&mut self, it: &Item) {
        self.drop_3d(it);
        for v in 0..VIEWS {
            if let Some(s) = it.spans[1 + v] {
                self.fills[v].retire(s);
            }
            if let Some(s) = it.spans[1 + VIEWS + v] {
                self.segs[v].retire(s);
            }
            if let Some(s) = it.spans[1 + 2 * VIEWS + v] {
                self.overlay[v].retire(s);
            }
        }
    }
    /// `n` rows of the objects in a row, for whoever is given them.
    fn keep_rows(&mut self, n: usize) -> u32 {
        let start = self.objects.data.len();
        self.objects.data.resize(start + n, [0; 4]);
        self.objects.mark(start..start + n);
        start as u32
    }
    /// Write `it`'s triangles into the 3D tables, once they are derived, and
    /// its row there as it is now.
    fn write_3d(&mut self, it: &mut Item) {
        if let Some(m) = it.mesh.take() {
            it.colour = m.colour;
            it.corners = m.corners.len() as u32;
            // (A row given to it beforehand is its own and nothing's yet.)
            if !m.corners.is_empty() && !self.again(it, &m) {
                let row = self.row(it, Self::on_3d(it));
                it.object = self.objects.place(it.object, &[row], |r| *r);
                let object = it.object.map_or(0, |s| s.start);
                it.faces = self
                    .faces
                    .place(it.faces, &m.faces, |f| FaceRow { object, ..*f });
                let first = it.faces.map_or(0, |s| s.start);
                let had = it.spans[0];
                it.spans[0] = self.tris.place(had, &m.corners, |c| Corner {
                    face: first + c.face,
                    ..*c
                });
                let start = |s: Option<Span>| s.map(|s| s.start);
                debug_assert!(had.is_none() || start(had) == start(it.spans[0]));
                if let (None, Some(s)) = (had, it.spans[0]) {
                    self.write_over(s);
                }
            }
        }
        self.write_row(it, Self::on_3d(it));
        self.note_laid(it, Self::on_3d(it));
    }
    /// Whether `it`'s triangles are shown now, and where they are.
    fn note_laid(&mut self, it: &mut Item, shown: bool) {
        let at = it.spans[0].filter(|_| it.brush && shown);
        let now = at.map(|s| [s.start, it.corners]);
        let was = std::mem::replace(&mut it.laid, now);
        if was == now {
            return;
        }
        if let Some([at, n]) = was {
            self.brush_chunks.remove(at, n);
        }
        if let Some([at, n]) = now {
            self.brush_chunks.add(at, n);
        }
    }
    /// Whether `it` is in the 3D view. One that is not keeps its place in the
    /// tables: its row says so, and the chunks (`cull`) leave it out.
    fn on_3d(it: &Item) -> bool {
        !it.filtered && !it.parked
    }
    /// `it`'s row in the objects' table.
    fn row(&self, it: &Item, shown: bool) -> ObjectRow {
        let pose = it.pose.map_or(0, |s| s.start);
        mesh_table::object_row(it.colour, shown, it.selected && !self.plain, pose)
    }
    /// Write it there, if it is not that already. Returns whether that shows,
    /// hides or moves it.
    fn write_row(&mut self, it: &Item, shown: bool) -> bool {
        let Some(at) = it.object.map(|s| s.start as usize) else {
            return false;
        };
        let row = self.row(it, shown);
        let was = std::mem::replace(&mut self.objects.data[at], row);
        if was == row {
            return false;
        }
        self.objects.mark(at..at + 1);
        // (Its tint alone changes nothing of where it is.)
        let turned = (was[3] ^ row[3]) & !mesh_table::LIT != 0;
        if turned {
            self.turn(it);
        }
        turned
    }
    /// `it` is drawn elsewhere, or no more, or again.
    fn turn(&mut self, it: &Item) {
        let corners = |s: Span| s.start as usize..(s.start + s.cap) as usize;
        self.turned.extend(it.spans[0].map(corners));
    }
    /// Draw `it` at the runtime transform `rows`, or where it was authored.
    fn write_pose(&mut self, it: &mut Item, rows: Option<[ObjectRow; POSE_ROWS]>) {
        if it.object.is_none() || (rows.is_none() && it.pose.is_none()) {
            return;
        }
        it.pose = match rows {
            Some(rows) => self.objects.place(it.pose, &rows, |r| *r),
            None => {
                it.pose.into_iter().for_each(|s| self.objects.leave(s));
                None
            }
        };
        if !self.write_row(it, Self::on_3d(it)) {
            self.turn(it);
        }
    }
    /// Take `it`'s triangles out of `tables`, as they were derived, to be
    /// written again. Its runtime transform is written now.
    fn lift(&mut self, tables: Tables<'_>, it: &mut Item) {
        let pose = it.pose.take().map(|s| {
            let at = s.start as usize;
            <[ObjectRow; POSE_ROWS]>::try_from(&tables.objects[at..at + POSE_ROWS])
        });
        if let Some(m) = it.written(tables) {
            (it.spans[0], it.faces, it.object) = (None, None, None);
            it.laid = None;
            it.mesh = Some(m);
            it.pose = pose
                .and_then(Result::ok)
                .and_then(|rows| self.objects.place(None, &rows, |r| *r));
        }
    }
    /// Write `it` (tinted for its selection) into its spans.
    fn write(&mut self, it: &mut Item) {
        self.write_3d(it);
        self.write_2d(it);
    }
    fn write_2d(&mut self, it: &mut Item) {
        let sel = it.selected;
        // A filtered item keeps its derived data and writes nothing: its
        // spans retire, and come back by a re-write when it shows again.
        let on = !it.filtered;
        let some = |n: usize| if on { n } else { 0 };
        for v in 0..VIEWS {
            let (fill, segs) = (
                &it.fill[v][..some(it.fill[v].len())],
                &it.segs[v][..some(it.segs[v].len())],
            );
            it.spans[1 + v] = self.fills[v].place(it.spans[1 + v], fill, |f| *f);
            it.spans[1 + VIEWS + v] =
                self.segs[v].place(it.spans[1 + VIEWS + v], segs, |&(s, role)| {
                    tint_seg(s, role, sel)
                });
            let over: Vec<(Seg, Role)> = if sel && on {
                it.segs[v]
                    .iter()
                    .copied()
                    .filter(|x| x.1 == Role::Outline)
                    .collect()
            } else {
                Vec::new()
            };
            it.spans[1 + 2 * VIEWS + v] =
                self.overlay[v].place(it.spans[1 + 2 * VIEWS + v], &over, |&(s, role)| {
                    tint_seg(s, role, true)
                });
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Brush(u32),
    Thing(u32),
}

/// The versions the pickups' lights were last taken at: the entities' lights,
/// the entity table (where each is asked whether it is hidden), the Effects',
/// the armed projectiles' and the emissive brushes'.
#[derive(Clone, PartialEq)]
struct PickupSeen {
    things: u64,
    asked: Option<u64>,
    effects: u64,
    rockets: u64,
    aux: u64,
}

pub struct Scene {
    brush_cursor: Option<Cursor>,
    thing_cursor: Option<Cursor>,
    brushes: Vec<Option<Item>>,
    things: Vec<Option<Item>>,
    /// The cables between path nodes (`cables`), by the slot of the node
    /// each starts from: how it hangs, and what is drawn of it.
    strung: BTreeMap<u32, (crate::cables::Hung, Item)>,
    cables: crate::cables::Cables,
    /// How many have been made so far (tests).
    pub cables_made: usize,
    selected: HashSet<ObjectRef>,
    selected_version: u64,
    pub pools: Pools,
    /// Bumped whenever any pool changes: a view whose camera and this are
    /// unchanged is not drawn again.
    pub generation: u64,
    /// Objects whose geometry was re-derived by the last `sync` / in total.
    pub rebuilt_last: usize,
    pub rebuilt_total: usize,
    /// Brushes drawn ([`Scene::brushes_drawn`]).
    drawn: usize,
    /// World bounds of the drawn brush geometry (camera framing).
    pub bounds: ([f64; 3], [f64; 3]),
    /// The selection is to be tinted again; the hidden lights read again,
    /// which are out while `hidden_out` ([`Scene::set_prefs`]).
    repaint: bool,
    relight: bool,
    hidden_out: bool,
    /// The map is being edited ([`Scene::set_editing`]).
    editing: bool,
    /// The view filters' hidden groups (`filters::ViewFilters::mask`).
    filter_mask: u32,
    /// Ids of hidden visgroups' members, and the cordon's box while it is
    /// on (`filters::ViewFilters`), with the version they were copied at.
    filter_ids: std::collections::HashSet<String>,
    filter_cordon: Option<([f64; 3], [f64; 3])>,
    filter_version: Option<u64>,
    /// The objects the filters leave out, and a version bumped when that
    /// set changes (the editor's picking copies it then, not per frame).
    pub filtered: HashSet<ObjectRef>,
    pub filtered_version: u64,
    /// In a match on several machines in a Big World: what is live round the
    /// others alone, which is neither made nor drawn here, and what went in
    /// or out since the last [`Scene::sync`].
    pub bubble: fio_sim::streaming::bubble::Bubble,
    flipped: fio_sim::streaming::bubble::Flipped,
    /// The versions of it and of the entity table's rows that the sprites and
    /// models last took.
    left_out_seen: (u64, u64, Option<fio_world::Handle>),
    /// Whom the view is through the eyes of: not drawn (`watching.rs`).
    pub watched: Option<fio_world::Handle>,
    /// The same for the decals.
    placed_seen: u64,
    /// The entities' lights that are lit (`light_color`, `light_params` and
    /// position, and their shadows); `lights_version` moves when one changes,
    /// so the renderer packs them only then.
    pub lights: crate::light_table::LightTable,
    /// Lights on what the editor draws elsewhere, by slot, and how far.
    pub carried_lights: Vec<(u32, [f64; 3])>,
    /// Those drawn on their way, by slot: the light as drawn and as it is
    /// ([`Scene::place_lights`]).
    lights_placed: BTreeMap<u32, (LightRow, crate::light_table::Light)>,
    pub lights_version: u64,
    /// The brush slots whose shadow caster ([`Scene::shadow_caster`]) changed,
    /// and a version that moves when one that stands still did
    /// ([`Scene::standing_shadow_casters`]).
    pub caster_changes: ChangeLog<u32>,
    /// `Textures::holes_version` at the last [`Scene::cut_out`].
    holes_seen: u64,
    pub standing_version: u64,
    /// The emissive brushes' and screens' lights, after all the others.
    pub aux_lights: crate::aux_lights::AuxLights,
    /// The light Play's portals give ([`Scene::sync_portal_lights`]).
    pub portal_lights: crate::portal_lights::PortalLights,
    pub muzzle_lights: crate::muzzle_lights::MuzzleLights,
    /// The portals (their rows) whose picture the last frame drew, as the
    /// renderer says.
    pub portals_in_view: Vec<usize>,
    /// The Lights' cookie images (`light_cookies.intern_cookie`): id = the
    /// index + 1, written into a light's row (`cookie_code`). Only grows.
    pub cookies: Vec<String>,
    /// The thing slots of the lit lamps that stand in for the sun, a sky
    /// cycle's (`fio_sim::sky_cycle::FOLLOWS_SUN`).
    pub sun_lamps: std::collections::BTreeSet<u32>,
    /// The Effects' rows, scorch decals and lights (`effects`): synced by
    /// [`Scene::sync_effects`].
    pub effects: crate::effects::Effects,
    /// The entity table's version when its flyers were last looked for.
    flown: Option<u64>,
    /// The placed decals' rows and images (`placed_decals`): synced with
    /// the entities.
    pub placed: crate::placed_decals::PlacedDecals,
    /// The brush textures (None: untextured, as in tests without assets).
    pub textures: Option<crate::textures::Textures>,
    /// Entity classes for the filter groups (made on first use).
    registry: Option<fio_entities::Registry>,
    /// The entity table the entity passes read (`EntityTable`), and the
    /// sprite pass's data made from it. Refreshed from the things journal:
    /// only the rows it names are read (in Play too: a monster moving
    /// writes the World, so it is journalled like an edit).
    pub entities: fio_sim::entity_table::EntityTable,
    pub sprites: crate::sprites::Sprites,
    /// The lights the pickups are lit by, and what they were last taken at.
    pickup_lights: crate::pickup_lights::PickupLights,
    pickup_lights_seen: Option<PickupSeen>,
    /// The model pass's data (`crate::models`): None draws no models (tests
    /// without a project).
    pub models: Option<crate::models::Models>,
    /// Moves whenever a brush or a thing does ([`Scene::sync`]).
    pub objects_version: u64,
    /// The map's terrains as drawn (`crate::terrain`): brought up to date
    /// by the app, for the camera it draws from.
    pub terrain: crate::terrain::TerrainView,
    /// Play's portals as the 3D view draws them (`portal_views`), and a
    /// version moved whenever a row changes ([`Scene::sync_portals`]).
    pub portals: Vec<crate::portal_views::PortalRow>,
    portal_looks: Vec<crate::portal_views::Look>,
    pub portals_version: u64,
    /// What the players look like (Settings > Appearance).
    pub looks: [crate::monster_looks::Look; 2],
    /// Whom each player of a match on several machines chose at theirs, by
    /// place; none: it is played at this one alone.
    pub chosen: Vec<crate::monster_looks::Look>,
    /// Split screen: where Player 2 looks from.
    pub eye2: Option<[f64; 3]>,
    /// The mirrors, as the 3D view may show them.
    pub mirrors: crate::mirror_views::Mirrors,
    /// The brushes with a mirror face (some may have lost theirs since).
    mirror_slots: std::collections::BTreeSet<u32>,
    /// The slots of the brushes with a type label, and of the tagged brushes
    /// and things (some may have lost theirs since): what the 2D views'
    /// words are made of.
    label_slots: std::collections::BTreeSet<u32>,
    tag_slots: [std::collections::BTreeSet<u32>; 2],
    /// The collision overlay's lines (`crate::collision::Overlay`).
    pub collision: crate::collision::Overlay,
    /// The console's `sg`, `hitboxes` and `debugsounds` (debug_draw.rs).
    pub debug: crate::debug_draw::DebugDraw,
    /// The entities' icons, wireframes, radii and names, the portals, the
    /// light volumes and the links, for the editor's views.
    pub marks: crate::view_marks::ViewMarks,
    /// The 3D view's floor grid, outlines and links (passes/aids.rs).
    pub aids: crate::view_aids::Aids,
    /// `waterquality cheap`: every water draws cheap, its brush's High
    /// quality or not.
    pub water_cheap: bool,
    /// `reflections off`: no screen-space reflections anywhere.
    pub no_reflections: bool,
    /// `radiosity` ([`Scene::set_radiosity`]).
    radiosity: bool,
    /// The map's own ([`Scene::sync_radiosity`]), and the `starts_version`
    /// it was read at.
    map_radiosity: (Option<u64>, bool),
    /// Settings > Advanced's rows, as they come out on this computer.
    pub graphics: crate::graphics::Graphics,
    /// Thing slots the journal named since the table's last refresh, and
    /// whether the whole table must be read (first sync, journal overflow).
    thing_changes: Vec<u32>,
    things_full: bool,
    /// How often the whole map was read, not what changed alone.
    pub whole_reads: u64,
    /// [`Scene::ask`] has asked for the brushes' pictures and read the things
    /// for the first `sync`.
    asked: bool,
    /// Told of every picture and model that comes, from [`Scene::ask`] on.
    heard: Option<std::sync::mpsc::Receiver<()>>,
    /// Whether the table was last refreshed for Play.
    entities_play: Option<bool>,
    /// The finish the 3D view is drawn with (the map's HD look, or in Play
    /// the sky cycle's moment) and a version bumped when it changes: the
    /// renderer re-reads it then, never per frame.
    pub look: crate::hd::Look,
    pub look_version: u64,
    /// What the console has in place of the map's own picture.
    pub picture: crate::hd::Asked,
    /// What the look was last made from: (the cycle's, its look version)
    /// or (the map's, `starts_version`); and what the console asked for.
    look_key: Option<(bool, u64, crate::hd::Asked)>,
    /// Bumped when the things journal names a PlayerStart (where the map's
    /// HD look lives), and which thing slots hold one.
    starts_version: u64,
    start_slots: Vec<bool>,
    /// The sky panorama the 3D view draws (`crate::sky`), and the map's
    /// own panorama with the `starts_version` it was read at.
    pub sky: crate::sky::SkyView,
    /// Where the map's curves touch each other.
    pub seams: crate::curve_mesh::Seams,
    /// Which corners of the brushes with Smooth Shading meet.
    pub smooth: crate::smooth_brushes::Smooth,
    /// The glass and water brushes their own passes draw.
    pub see_through: crate::see_through::SeeThrough,
    /// The light the water casts ([`Scene::sync_caustics`]).
    pub caustics: crate::water_caustics::Caustics,
    /// The clock the clouds drift by: Play's, 0 in the editor.
    pub sky_time: f64,
    /// The reflection probes, where they are now, their rows of the entity
    /// table and the version of those they were found at.
    pub probes: Vec<crate::water_joins::Probe>,
    probe_rows: Vec<u32>,
    probes_seen: Option<u64>,
    /// Moves when every object is made anew (a map came).
    pub epoch: u64,
    /// The water's version and `filtered_version` it was worked out at.
    caustics_seen: Option<(u64, u64, bool)>,
    /// The trigger, gravity, section and clip volumes the editor shows.
    pub tools: crate::brush_shapes::Tools,
    /// Every brush's edges, followed only while a display mode draws them
    /// ([`Scene::wants_edges`]).
    pub edges: crate::brush_shapes::Shapes,
    /// View > Display's mode, as it is shown now ([`Scene::set_display`]).
    display: crate::brush_shapes::Display,
    /// The brushes' meshes are to be derived again (Solid Lit went on or
    /// off).
    restyle: bool,
    sky_map: (Option<u64>, String),
    /// The drawn brushes' 2D descriptions, gathered again only when the
    /// scene's generation moves (`labels_2d`).
    labels: Vec<Label2D>,
    tags: Vec<Tag2D>,
    /// What the labels and tags were gathered at: `filtered_version`; `None`
    /// once an object with one changed.
    labels_seen: Option<u64>,
    /// Moves when [`Scene::labels_2d`] gives others.
    pub labels_version: u64,
    /// Brush slots drawn away from where they were authored (Play's
    /// runtime transforms), and how far [`Scene::sync_brush_poses`] has
    /// followed what moves.
    posed: HashSet<u32>,
    pose_seen: Following,
    /// How far of the records gone to the disk has been read.
    paged_seen: u64,
    /// The slots of the brushes Play may move that were written as authored
    /// since.
    pose_due: Vec<u32>,
    /// Brushes the last [`Scene::sync_brush_poses`] looked at.
    pub poses_looked: usize,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

fn tint_seg(mut s: Seg, role: Role, sel: bool) -> Seg {
    if sel && role == Role::Outline {
        s[4..8].copy_from_slice(&SELECTED_2D);
        s[8] = 2.0;
    }
    s
}

/// Whether the monster in `row` flies and is alive.
fn a_flyer(entities: &fio_sim::entity_table::EntityTable, row: usize) -> Option<i32> {
    let key = match entities.sprite_directions(row) {
        Some(views) => views[0],
        None => entities.sprite_key(row),
    };
    let recipe = entities.sprite_recipes().get(usize::try_from(key).ok()?)?;
    let name = recipe.first()?.0.strip_prefix("msprite_flying_")?;
    (!name.contains("dead_") && !entities.hidden(row)).then_some(key)
}

/// Which way one looks who is turned by `angle`; one that always looks at
/// whoever looks at it: no way.
fn ahead(always: bool, angle: f64) -> [f64; 2] {
    if always {
        [0.0; 2]
    } else {
        [angle.sin(), angle.cos()]
    }
}

/// How `who` is drawn, if they are there and can fly.
fn flyer(
    entities: &fio_sim::entity_table::EntityTable,
    sprites: &crate::sprites::Sprites,
    players: &[Figure],
    who: Who,
) -> Option<Flyer> {
    match who {
        Who::Monster(slot, gen) => {
            let row = entities.row(fio_world::Handle { slot, gen })?;
            let given = entities.worn().any(|w| w.0 == row && w.1);
            let key = match a_flyer(entities, row) {
                None if given => entities.sprite_key(row),
                key => key?,
            };
            let [wide, high] = entities.sprite_size(row).map(f64::from);
            let turns = sprites.beats(key);
            Some(Flyer {
                at: entities.pos(row),
                size: if turns { 0.5 * (wide + high) } else { high },
                faces: ahead(turns, entities.monster_angle(row).to_radians()),
                colour: sprites.tint_of(key).unwrap_or([1.0; 3]),
                much: if given { 1.0 } else { crate::trails::DRIVE },
            })
        }
        Who::Player(place) => {
            let f = players.iter().find(|f| f.player == place)?;
            let dead = matches!(
                f.body.pose,
                fio_sim::play_camera::Pose::Marine { dead: true, .. }
            );
            ((f.look.flies() || f.trail) && !dead).then(|| Flyer {
                at: f.body.pos,
                size: f.body.size[1],
                faces: ahead(f.look.beats(), f.body.angle),
                colour: f.look.colour().unwrap_or([1.0; 3]),
                much: if f.trail { 1.0 } else { crate::trails::DRIVE },
            })
        }
    }
}

impl Scene {
    pub fn new() -> Scene {
        let mut scene = Scene {
            brush_cursor: None,
            thing_cursor: None,
            brushes: Vec::new(),
            things: Vec::new(),
            strung: BTreeMap::new(),
            cables: Default::default(),
            cables_made: 0,
            selected: HashSet::new(),
            selected_version: 0,
            pools: Pools::new(),
            generation: 0,
            rebuilt_last: 0,
            rebuilt_total: 0,
            drawn: 0,
            bounds: ([f64::MAX; 3], [f64::MIN; 3]),
            filter_mask: 0,
            filter_ids: Default::default(),
            filter_cordon: None,
            filter_version: None,
            repaint: false,
            relight: false,
            hidden_out: false,
            editing: false,
            filtered: HashSet::new(),
            filtered_version: 0,
            bubble: Default::default(),
            flipped: Default::default(),
            left_out_seen: (0, 0, None),
            watched: None,
            placed_seen: 0,
            textures: None,
            lights: Default::default(),
            carried_lights: Vec::new(),
            lights_placed: BTreeMap::new(),
            lights_version: 0,
            caster_changes: ChangeLog::default(),
            holes_seen: 0,
            standing_version: 0,
            aux_lights: Default::default(),
            portal_lights: Default::default(),
            muzzle_lights: Default::default(),
            portals_in_view: Vec::new(),
            cookies: Vec::new(),
            sun_lamps: Default::default(),
            effects: Default::default(),
            flown: None,
            placed: Default::default(),
            registry: None,
            entities: Default::default(),
            sprites: Default::default(),
            pickup_lights: Default::default(),
            pickup_lights_seen: None,
            models: None,
            terrain: Default::default(),
            objects_version: 0,
            portals: Vec::new(),
            portal_looks: Vec::new(),
            portals_version: 0,
            looks: Default::default(),
            chosen: Vec::new(),
            eye2: None,
            mirrors: Default::default(),
            mirror_slots: Default::default(),
            label_slots: Default::default(),
            tag_slots: Default::default(),
            paged_seen: 0,
            collision: Default::default(),
            seams: Default::default(),
            smooth: Default::default(),
            marks: Default::default(),
            aids: Default::default(),
            debug: Default::default(),
            water_cheap: false,
            no_reflections: false,
            radiosity: false,
            map_radiosity: (None, false),
            graphics: Default::default(),
            thing_changes: Vec::new(),
            things_full: true,
            whole_reads: 0,
            asked: false,
            heard: None,
            entities_play: None,
            look: Default::default(),
            look_version: 0,
            picture: Default::default(),
            look_key: None,
            starts_version: 0,
            start_slots: Vec::new(),
            sky: Default::default(),
            see_through: Default::default(),
            caustics: Default::default(),
            sky_time: 0.0,
            probes: Vec::new(),
            probe_rows: Vec::new(),
            probes_seen: None,
            epoch: 0,
            caustics_seen: None,
            tools: Default::default(),
            edges: Default::default(),
            display: Default::default(),
            restyle: false,
            sky_map: (None, String::new()),
            labels: Vec::new(),
            tags: Vec::new(),
            labels_seen: None,
            labels_version: 0,
            posed: HashSet::new(),
            pose_seen: Following::default(),
            pose_due: Vec::new(),
            poses_looked: 0,
        };
        scene.count_afresh();
        scene
    }

    /// Start every version a renderer follows where no scene before this
    /// one has been: a world opened after another may change as often as it
    /// did, and its data must not pass for the other's.
    fn count_afresh(&mut self) {
        static SCENES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let at = SCENES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32;
        self.entities.count_from(at);
        self.caster_changes.count_from(at);
        self.aux_lights.changes.count_from(at);
        self.see_through.versions = [at; 3];
        self.sprites.count_from(at);
        let (fx, placed, aux, marks) = (
            &mut self.effects,
            &mut self.placed,
            &mut self.aux_lights,
            &mut self.marks,
        );
        for version in [
            &mut self.generation,
            &mut self.filtered_version,
            &mut self.lights_version,
            &mut self.standing_version,
            &mut self.objects_version,
            &mut self.portals_version,
            &mut self.look_version,
            &mut self.starts_version,
            &mut self.epoch,
            &mut fx.fires_version,
            &mut fx.explosions_version,
            &mut fx.particles_version,
            &mut fx.hazes_version,
            &mut fx.trails.version,
            &mut fx.decals_version,
            &mut fx.drops_version,
            &mut fx.lights_version,
            &mut fx.lamps_version,
            &mut placed.version,
            &mut placed.layers_version,
            &mut aux.version,
            &mut aux.lamps_version,
            &mut self.portal_lights.version,
            &mut marks.version,
            &mut marks.wires_version,
            &mut marks.lines_version,
            &mut self.terrain.lines_version,
            &mut self.mirrors.version,
            &mut self.collision.version,
            &mut self.debug.version,
            &mut self.aids.lines_version,
            &mut self.aids.version,
            &mut self.see_through.version,
            &mut self.caustics.version,
            &mut self.tools.shapes.version,
            &mut self.edges.version,
        ] {
            *version = at;
        }
    }

    /// What the settings ask of the 3D view: whether a selected brush is
    /// tinted (`[Display] sync_selection`), and whether a hidden light is
    /// out (always in Play; while editing, `[Display] hide_hidden_lights`).
    /// A change re-tints the selection, or reads the hidden lights again,
    /// at the next [`Scene::sync`].
    pub fn set_prefs(&mut self, highlight: bool, hidden_out: bool) {
        self.repaint |= self.pools.plain == highlight;
        self.pools.plain = !highlight;
        self.relight |= self.hidden_out != hidden_out;
        self.hidden_out = hidden_out;
    }

    /// Whether the map is being edited. What the streaming has switched off
    /// is then out of the 3D view and of its lights and shadows alone: the
    /// 2D views show the whole map, but for what a section switched off
    /// hides. In Play it is hidden everywhere.
    /// Nothing may be parked when this changes.
    pub fn set_editing(&mut self, on: bool) {
        self.editing = on;
        self.marks.editing = on;
    }

    /// Take the view filters (`None` in Play: Play shows all): their
    /// groups, hidden visgroups and cordon. Only a new version re-tests
    /// each object's cached group, id and bounds, and rewrites only the
    /// objects that flip; nothing is re-derived. Returns whether it changed.
    pub fn set_filters(&mut self, f: Option<&crate::filters::ViewFilters>) -> bool {
        let version = f.map(|f| f.version);
        if version == self.filter_version {
            return false;
        }
        self.filter_version = version;
        match f {
            Some(f) => {
                self.filter_mask = f.mask();
                self.filter_ids = f.hidden_ids().clone();
                self.filter_cordon = f.cordon_box();
            }
            None => {
                self.filter_mask = 0;
                self.filter_ids.clear();
                self.filter_cordon = None;
            }
        }
        self.retest_filters();
        true
    }

    /// Show the world in `display`. Only Solid Lit draws other meshes than
    /// the rest (every brush, in its colour alone): the next
    /// [`Scene::sync`] derives them again.
    pub fn set_display(&mut self, display: crate::brush_shapes::Display) {
        use crate::brush_shapes::Display::SolidLit;
        self.restyle |= (self.display == SolidLit) != (display == SolidLit);
        self.display = display;
    }

    pub fn display(&self) -> crate::brush_shapes::Display {
        self.display
    }

    /// Whether the display mode draws the brushes' edges (Overlay's
    /// triangles are lines of the meshes where the adapter draws those).
    pub fn wants_edges(&self) -> bool {
        use crate::brush_shapes::Display;
        matches!(self.display, Display::Wireframe | Display::Overlay)
    }

    pub fn is_selected(&self, o: &ObjectRef) -> bool {
        self.selected.contains(o)
    }

    /// Bring the terrains up to date (`terrain::TerrainView::sync`): the
    /// session's in Play, else the editor's.
    pub fn sync_terrain(
        &mut self,
        world: &World,
        session: Option<&fio_sim::session::PlaySession>,
        eye: crate::terrain::Eye,
    ) {
        let _stage = fio_prof::tally::within("terrain");
        self.terrain.hidden = self.filter_mask & (1 << crate::filters::group::TERRAIN) != 0;
        let (at, bounds) = (self.objects_version, self.bounds);
        self.terrain
            .sync(world, session, &eye, at, bounds, self.textures.as_mut());
    }

    /// Set the filter groups alone (no visgroups, no cordon); whether that
    /// changed anything.
    pub fn set_filter_mask(&mut self, mask: u32) -> bool {
        if mask == self.filter_mask && self.filter_ids.is_empty() && self.filter_cordon.is_none() {
            return false;
        }
        self.filter_mask = mask;
        self.filter_ids.clear();
        self.filter_cordon = None;
        // Whatever ViewFilters come next are taken.
        self.filter_version = Some(u64::MAX);
        self.retest_filters();
        true
    }

    /// Re-test each object against the filters; write those that flip.
    fn retest_filters(&mut self) {
        let mut flipped = false;
        let (mask, ids, cordon) = (self.filter_mask, &self.filter_ids, self.filter_cordon);
        for (brush, table) in [(true, &mut self.brushes), (false, &mut self.things)] {
            for (slot, it) in table.iter_mut().enumerate() {
                let Some(it) = it else { continue };
                let f = hidden_by(mask, ids, cordon, it);
                if f == it.filtered {
                    continue;
                }
                it.filtered = f;
                self.pools.write(it);
                let h = fio_world::Handle {
                    slot: slot as u32,
                    gen: it.gen,
                };
                let o = if brush {
                    ObjectRef::Brush(h)
                } else {
                    ObjectRef::Thing(h)
                };
                if f {
                    self.filtered.insert(o);
                } else {
                    self.filtered.remove(&o);
                }
                flipped = true;
            }
        }
        for (slot, (hung, it)) in &mut self.strung {
            let f = hidden_by(mask, ids, cordon, it) || ids.contains(&*hung.ids[1]);
            if f != it.filtered {
                it.filtered = f;
                let lit = if f {
                    Vec::new()
                } else {
                    crate::cables::light(hung)
                };
                self.aux_lights.string(*slot, lit);
                self.pools.write(it);
                flipped = true;
            }
        }
        if flipped {
            self.caster_changes.all();
            self.standing_version += 1;
            self.filtered_version += 1;
            self.generation += 1;
        }
    }

    /// Settings > Advanced's rows, when they were read or changed.
    pub fn set_graphics(&mut self, g: crate::graphics::Graphics) {
        use crate::graphics::Knob;
        let was = std::mem::replace(&mut self.graphics, g);
        if was == g {
            return;
        }
        // (The console's word for the session stands until the row moves.)
        if was.get(Knob::Radiosity) != g.get(Knob::Radiosity) {
            self.set_radiosity(match self.radiosity_by_hand() {
                true => g.on(Knob::Radiosity),
                false => self.map_radiosity.1,
            });
        }
        // (The look without its clouds, or with them again.)
        self.look_key = None;
        self.sky.cube_size = g.get(Knob::SkySize) as u32;
        self.terrain.less_grass = 1.0 - g.get(Knob::Grass) / 100.0;
        self.sprites.most_bodies(g.get(Knob::Bodies) as usize);
        self.terrain.ground.less_detail = 1.0 - f64::from(g.get(Knob::TerrainDetail)) / 100.0;
    }

    /// The lights of the water shown now; called before the lights are
    /// packed. Nothing where no water changed.
    pub fn sync_caustics(&mut self) {
        let water = self.see_through.versions[crate::see_through::Kind::Water as usize];
        let on = self.graphics.on(crate::graphics::Knob::Caustics);
        let key = (water, self.filtered_version, on);
        if self.caustics_seen == Some(key) {
            return;
        }
        self.caustics_seen = Some(key);
        fio_prof::tally::rows(self.see_through.water.len());
        let shown = |p: &&crate::see_through::Pane| {
            on && !self.filtered.contains(&ObjectRef::Brush(p.handle))
        };
        let waters: Vec<_> = self.see_through.water.values().filter(shown).collect();
        self.caustics.sync(&waters);
    }

    /// In a match on several machines in a Big World: work out what of the
    /// live world is this machine's own to show, seen from `eye` (all of it
    /// in any other Play, and without one). The next [`Scene::sync`] makes
    /// what came in and lets go of what went out; the world is not told.
    pub fn sync_bubble(&mut self, session: Option<&fio_sim::session::PlaySession>, eye: [f64; 3]) {
        let flipped = match session {
            Some(s) => s.own_bubble(eye, &mut self.bubble),
            None => self.bubble.all(),
        };
        if flipped.brushes.is_empty() && flipped.things.is_empty() {
            return;
        }
        let (brushes, things) = self.bubble.out();
        self.entities.elsewhere.clone_from(things);
        self.aux_lights.elsewhere.clone_from(brushes);
        self.aux_lights.flipped.extend(&flipped.brushes);
        self.flipped.brushes.extend(flipped.brushes);
        self.flipped.things.extend(flipped.things);
    }

    /// Note whether `o` is filtered out.
    fn note_filtered(&mut self, o: ObjectRef, f: bool) {
        let changed = if f {
            self.filtered.insert(o)
        } else {
            self.filtered.remove(&o)
        };
        if changed {
            self.filtered_version += 1;
        }
    }

    fn table(&mut self, k: Key) -> (&mut Vec<Option<Item>>, usize) {
        match k {
            Key::Brush(s) => (&mut self.brushes, s as usize),
            Key::Thing(s) => (&mut self.things, s as usize),
        }
    }

    /// Bring the pools up to date with `world` and the selection; returns
    /// whether anything changed (and so needs uploading and drawing).
    pub fn sync(&mut self, world: &mut World, selection: &[ObjectRef]) -> bool {
        let _stage = fio_prof::tally::within("scene");
        self.see_through.sync(world);
        self.tools
            .shapes
            .sync(world, |k| k != crate::brush_shapes::Kind::Body);
        if self.wants_edges() {
            self.edges
                .sync(world, |k| k == crate::brush_shapes::Kind::Body);
        } else {
            self.edges.stop(world);
        }
        self.rebuilt_last = 0;
        // (object, geometry changed): journal rows re-derive; selection
        // flips only re-tint.
        let mut touched: Vec<(Key, bool)> = Vec::new();
        let mut rebuild = false;
        match self.brush_cursor {
            None => {
                self.brush_cursor = Some(world.subscribe_brushes(ALL));
                rebuild = true;
            }
            Some(c) => match world.drain_brushes(c) {
                Drained::Overflow => rebuild = true,
                Drained::Rows(rows) => {
                    touched.extend(rows.into_iter().map(|(s, _)| (Key::Brush(s), true)))
                }
            },
        }
        match self.thing_cursor {
            None => {
                self.thing_cursor = Some(world.subscribe_things(ALL));
                rebuild = true;
            }
            Some(c) => match world.drain_things(c) {
                Drained::Overflow => rebuild = true,
                Drained::Rows(rows) => {
                    touched.extend(rows.into_iter().map(|(s, _)| (Key::Thing(s), true)))
                }
            },
        }
        let flipped = std::mem::take(&mut self.flipped);
        touched.extend(flipped.brushes.into_iter().map(|s| (Key::Brush(s), true)));
        touched.extend(flipped.things.into_iter().map(|s| (Key::Thing(s), true)));
        rebuild |= std::mem::take(&mut self.restyle);
        self.whole_reads += u64::from(rebuild);
        self.objects_version += u64::from(rebuild || !touched.is_empty());
        if std::mem::take(&mut self.repaint) {
            touched.extend(self.selected.iter().map(|o| match o {
                ObjectRef::Brush(h) => (Key::Brush(h.slot), false),
                ObjectRef::Thing(h) => (Key::Thing(h.slot), false),
            }));
        }
        if std::mem::take(&mut self.relight) {
            let t = &world.things;
            touched.extend(
                (0..t.len())
                    .filter(|&r| hidden_light(world, r))
                    .map(|r| (Key::Thing(t.handle(r).slot), true)),
            );
        }
        if rebuild {
            // (What `ask` read a moment ago is not read again.)
            self.things_full = !self.asked;
        } else {
            self.thing_changes
                .extend(touched.iter().filter_map(|(k, _)| match k {
                    Key::Thing(s) => Some(*s),
                    Key::Brush(_) => None,
                }));
        }
        if rebuild {
            self.rebuild_all(world, selection);
            self.generation += 1;
            return true;
        }
        // The selection is a handful of objects: compared as a set.
        fio_prof::tally::rows(selection.len() + touched.len());
        if selection.len() != self.selected.len()
            || selection.iter().any(|o| !self.selected.contains(o))
        {
            let now: HashSet<ObjectRef> = selection.iter().copied().collect();
            for o in now.symmetric_difference(&self.selected) {
                touched.push(match o {
                    ObjectRef::Brush(h) => (Key::Brush(h.slot), false),
                    ObjectRef::Thing(h) => (Key::Thing(h.slot), false),
                });
            }
            self.selected = now;
            self.selected_version += 1;
        }
        if touched.is_empty() {
            return false;
        }
        let things = touched.iter().filter_map(|&(k, geometry)| match k {
            Key::Thing(s) => Some((s, geometry)),
            Key::Brush(_) => None,
        });
        let (changed, tinted): (Vec<_>, Vec<_>) = things.partition(|t| t.1);
        let changed = changed.into_iter().map(|t| t.0);
        for slot in self.cables.touched(world, changed) {
            self.string(world, slot);
        }
        for (slot, _) in tinted {
            self.tint_cable(slot);
        }
        // Curves that touch a changed one join it along other edges now, and
        // smooth brushes that do are lit differently.
        let brushes = touched.iter().filter_map(|&(k, geometry)| match k {
            Key::Brush(s) if geometry => Some(s),
            _ => None,
        });
        let mut joined = self.seams.update(world, brushes.clone());
        joined.extend(self.smooth.update(world, brushes));
        for &s in &joined {
            if let Some(Some(it)) = self.brushes.get_mut(s as usize) {
                it.made_of = None;
                if let Some(kept) = it.shown.take() {
                    self.pools.drop_3d(&kept);
                }
            }
        }
        touched.extend(joined.into_iter().map(|s| (Key::Brush(s), true)));
        // What goes first, for what comes to take its place, and a cell's
        // brushes together: they will go together (`holes`).
        let (editing, bubble) = (self.editing, &self.bubble);
        touched.sort_by_cached_key(|&(k, g)| {
            let k = match k {
                Key::Brush(s) => match world.brushes.slot_row(s) {
                    Some(r) if drawn_flags(world, r, editing, bubble) & bf::HIDDEN == 0 => {
                        (1, cell_of(world, r), s)
                    }
                    _ => (0, (0, 0), s),
                },
                Key::Thing(s) => (2, (0, 0), s),
            };
            (k, !g) // geometry first, so dedup keeps it
        });
        touched.dedup_by_key(|(k, _)| *k);
        // Many brushes to derive (a cell the player had not been near, a
        // large paste): on every core, as when all are.
        let stale: Vec<usize> = touched
            .iter()
            .filter_map(|&(k, geometry)| match k {
                Key::Brush(s) if geometry => world.brushes.slot_row(s),
                _ => None,
            })
            .filter(|&row| self.held(world, row).is_none())
            .collect();
        let mut made: Vec<Option<Derived>> = Vec::new();
        if stale.len() >= DERIVE_PARALLEL_MIN {
            made = self.derive(world, &stale);
        }
        let mut made = stale.into_iter().zip(made).peekable();
        for (k, geometry) in touched {
            let row = match k {
                Key::Brush(s) if geometry => world.brushes.slot_row(s),
                _ => None,
            };
            // Both in the touched brushes' order.
            let pre = made.next_if(|(r, _)| Some(*r) == row).and_then(|(_, d)| d);
            let pre = pre.map(|d| self.take_bounds(d));
            self.update_with(world, k, geometry, pre);
        }
        // What is on the disk is parked far away: its geometry goes too.
        let drop_kept = |it: &mut Item, pools: &mut Pools| {
            if let Some(kept) = it.shown.take() {
                pools.drop_3d(&kept);
                it.left = kept.spans[0];
            }
        };
        let away = |h| {
            let row = world.brushes.row(h);
            row.is_none_or(|r| world.brushes.is_away(r))
        };
        let read = std::mem::replace(&mut self.paged_seen, world.paged_out.version());
        match world.paged_out.since(read) {
            Some(gone) => {
                for h in gone.iter().filter(|h| away(**h)) {
                    if let Some(Some(it)) = self.brushes.get_mut(h.slot as usize) {
                        drop_kept(it, &mut self.pools);
                    }
                }
            }
            None if world.away() > 0 => {
                for (slot, it) in self.brushes.iter_mut().enumerate() {
                    let slot = slot as u32;
                    if let Some(it) = it.as_mut().filter(|it| it.shown.is_some()) {
                        if away(fio_world::Handle { slot, gen: it.gen }) {
                            drop_kept(it, &mut self.pools);
                        }
                    }
                }
            }
            None => {}
        }
        self.rebuilt_total += self.rebuilt_last;
        self.caster_changes.trim(0);
        self.tidy();
        self.generation += 1;
        true
    }

    /// How many brushes are drawn.
    pub fn brushes_drawn(&self) -> usize {
        self.drawn
    }

    /// Every texture the brushes name, decoded together on every core. While
    /// a map opens, those only parked brushes have wait.
    fn ask_brush_pictures(&mut self, world: &World) {
        let Some(t) = self.textures.as_mut() else {
            return;
        };
        let b = &world.brushes;
        let names: Vec<(String, bool)> = (0..b.len())
            .filter(|&r| fio_geometry::faces::is_textured(&b.records[r]))
            .flat_map(|r| {
                let now = !t.shown_first || !b.is_parked(r);
                let names = fio_geometry::faces::face_textures(&b.records[r]);
                names.into_iter().map(move |n| (n, now))
            })
            .collect();
        let now = names.iter().filter(|n| n.1).map(|n| n.0.as_str());
        let now: HashSet<&str> = now.collect();
        t.preload_some_now(names.iter().map(|n| n.0.as_str()), |n| now.contains(n));
    }

    /// Of a scene that has shown nothing yet: start loading what it will want
    /// of `world`, before the work of building it ([`Scene::sync`], the next
    /// thing asked of it). What `world` shows now comes first, the rest at
    /// [`Scene::load_rest`].
    pub fn ask(&mut self, world: &World, eye: [f64; 3]) {
        let (wake, heard) = std::sync::mpsc::channel();
        self.heard = Some(heard);
        if let Some(t) = self.textures.as_mut() {
            (t.shown_first, t.wake) = (true, Some(wake.clone()));
        }
        if let Some(m) = self.models.as_mut() {
            (m.shown_first, m.cache.wake) = (true, Some(wake));
        }
        self.ask_brush_pictures(world);
        self.sync_entities(world, None, eye);
        self.asked = true;
    }

    /// The map is on the screen: load what waited for that, and with
    /// `precache` what Play will want at any moment.
    pub fn load_rest(&mut self, world: &World, precache: bool) {
        // The models first: they have pictures of their own to ask for, which
        // then load among the others and not after them.
        if let Some(m) = self.models.as_mut() {
            m.shown_first = false;
            m.cache.load_rest();
        }
        if precache {
            self.precache(world);
        }
        self.heard = None;
        if let Some(t) = self.textures.as_mut() {
            (t.shown_first, t.wake) = (false, None);
            t.load_rest();
        }
    }

    /// Until every picture and model asked for is here, or `longest` has
    /// gone by: take what has come (a model asks for its own pictures then),
    /// `say` what is still on its way, and sleep until more comes.
    pub fn wait_for_loads(
        &mut self,
        world: &World,
        eye: [f64; 3],
        longest: std::time::Duration,
        mut say: impl FnMut(&str, f32),
    ) {
        use std::sync::mpsc::RecvTimeoutError::Disconnected;
        use std::time::Duration;
        let began = std::time::Instant::now();
        loop {
            // (Emptied first: what comes from here on is told again.)
            while self.heard.as_ref().is_some_and(|h| h.try_recv().is_ok()) {}
            self.sync_entities(world, None, eye);
            if let Some(t) = self.textures.as_mut() {
                t.poll();
            }
            let Some((what, part)) = self.waiting() else {
                return;
            };
            if began.elapsed() >= longest {
                return;
            }
            say(&what, part);
            let told =
                |h: &std::sync::mpsc::Receiver<()>| h.recv_timeout(Duration::from_millis(100));
            if self
                .heard
                .as_ref()
                .is_none_or(|h| told(h) == Err(Disconnected))
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn rebuild_all(&mut self, world: &World, selection: &[ObjectRef]) {
        self.epoch += 1;
        self.posed.clear();
        self.mirror_slots.clear();
        self.drawn = 0;
        // (None is kept hidden yet.)
        self.paged_seen = world.paged_out.version();
        self.label_slots.clear();
        self.labels_seen = None;
        self.tag_slots.iter_mut().for_each(|t| t.clear());
        self.brushes.clear();
        self.things.clear();
        self.strung.clear();
        self.cables.clear();
        self.aux_lights.unstring();
        self.pools.clear();
        self.selected = selection.iter().copied().collect();
        self.selected_version += 1;
        self.bounds = ([f64::MAX; 3], [f64::MIN; 3]);
        if !self.filtered.is_empty() {
            self.filtered.clear();
            self.filtered_version += 1;
        }
        // Before the brushes are built (they then only look them up).
        if !std::mem::take(&mut self.asked) {
            self.ask_brush_pictures(world);
        }
        // Every brush's mesh and 2D outlines are derived on every core, each
        // from its own record (textures are looked up: all loaded above),
        // then written to the pools in row order, as the serial loop wrote
        // them: the same bytes whatever the number of cores.
        let slots = (0..world.brushes.len()).map(|r| world.brushes.handle(r).slot);
        self.seams.clear();
        self.seams.update(world, slots.clone());
        self.smooth.clear();
        self.smooth.update(world, slots);
        let rows: Vec<usize> = (0..world.brushes.len()).collect();
        let derived = self.derive(world, &rows);
        // Held as long as they are: no more room than there are slots.
        let slots = |n: usize, slot: u32| n.max(slot as usize + 1);
        let n = rows
            .iter()
            .fold(0, |n, &r| slots(n, world.brushes.handle(r).slot));
        self.brushes.reserve_exact(n);
        let n = (0..world.things.len()).fold(0, |n, r| slots(n, world.things.handle(r).slot));
        self.things.reserve_exact(n);
        // Their rows lie by cell: the streaming shows and hides a cell at once.
        let mut order = rows;
        order.sort_by_cached_key(|&row| cell_of(world, row));
        let mut at = vec![0; order.len()];
        for (i, &row) in order.iter().enumerate() {
            at[row] = i as u32;
        }
        let own = self.pools.keep_rows(order.len());
        for (row, d) in derived.into_iter().enumerate() {
            let own = Span {
                start: own + at[row],
                cap: 1,
            };
            let mut pre = d.map(|d| self.take_bounds(d));
            match pre.as_mut().filter(|it| it.is_solid()) {
                Some(it) => it.object = Some(own),
                None => self.pools.objects.leave(own),
            }
            self.update_with(world, Key::Brush(world.brushes.handle(row).slot), true, pre);
        }
        for row in 0..world.things.len() {
            self.update(world, Key::Thing(world.things.handle(row).slot), true);
        }
        let nodes = world.things.of_kind(fio_world::Kind::PathNode);
        let nodes = nodes.map(|r| world.things.handle(r).slot);
        for slot in self.cables.touched(world, nodes) {
            self.string(world, slot);
        }
        self.rebuilt_total += self.rebuilt_last;
        self.caster_changes.all();
        // (They may be another project's pictures.)
        self.holes_seen = 0;
        self.standing_version += 1;
    }

    /// The cable from the path node in `slot`, or a node it hangs from, may
    /// be another now, or be gone: made again if it is.
    fn string(&mut self, world: &World, slot: u32) {
        let now = self.cables.hung(world, slot);
        // While editing one that is parked is in the 2D views alone.
        let now = now.filter(|h| !h.parked || self.editing);
        let was = self.strung.remove(&slot);
        let Some(hung) = now else {
            if let Some((_, it)) = was {
                self.pools.drop_item(&it);
                self.caster_changes.note(slot | CABLE_CASTER);
                self.aux_lights.string(slot, Vec::new());
            }
            return;
        };
        if let Some((had, it)) = was {
            if had == hung {
                self.strung.insert(slot, (had, it));
                self.tint_cable(slot);
                return;
            }
            // Where it was in the tables, as far as there is room.
            let mut fresh = self.derive_cable(&hung);
            let mut old = it;
            fresh.spans[1..].copy_from_slice(&old.spans[1..]);
            let room = |s: Option<Span>, n: usize| s.is_some_and(|s| n <= s.cap as usize);
            if fresh.mesh.as_ref().is_some_and(|m| {
                room(old.spans[0], m.corners.len()) && room(old.faces, m.faces.len())
            }) {
                fresh.spans[0] = old.spans[0].take();
                (fresh.faces, fresh.object) = (old.faces.take(), old.object.take());
            }
            self.pools.drop_3d(&old);
            self.strung.insert(slot, (hung, fresh));
        } else {
            let fresh = self.derive_cable(&hung);
            self.strung.insert(slot, (hung, fresh));
        }
        self.caster_changes.note(slot | CABLE_CASTER);
        let selected = self.cable_selected(slot);
        if let Some((hung, it)) = self.strung.get_mut(&slot) {
            let lit = if it.filtered {
                Vec::new()
            } else {
                crate::cables::light(hung)
            };
            self.aux_lights.string(slot, lit);
            it.selected = selected;
            self.pools.write(it);
        }
    }

    /// What is drawn of a cable that hangs so. Its place in the tables is the
    /// caller's to give.
    fn derive_cable(&mut self, hung: &crate::cables::Hung) -> Item {
        use crate::cables;
        self.cables_made += 1;
        let c = &hung.cable;
        let deep = c.deep(hung.from, hung.to);
        let line = cables::line(hung.from, hung.to, deep);
        let bare = self.display == crate::brush_shapes::Display::SolidLit;
        let texture = c.flags.map_or(&*c.texture, |f| f.picture());
        // (A banner without its picture is no banner.)
        let look = |_: &&mut _| c.flags.is_some() || !bare && !texture.is_empty();
        let layer = match self.textures.as_mut().filter(look) {
            Some(t) => t.resolve(texture).0,
            None => 0,
        };
        let (mut verts, mut indices) = (Vec::new(), Vec::new());
        let mut it = empty_item();
        match c.flags {
            Some(_) => cables::banner((hung.from, hung.to), deep, layer, &mut verts, &mut indices),
            None => cables::mesh(&line, c, layer, &mut verts, &mut indices),
        }
        // (What glows throws no shadow.)
        let caster = cables::shadow(&verts, &indices);
        (it.lo, it.hi) = (caster.lo.map(f64::from), caster.hi.map(f64::from));
        if let Some(kind) = c.bulbs {
            let glass = self
                .textures
                .as_mut()
                .map_or(0, |t| t.resolve(kind.picture()).0);
            let ends = (hung.from, hung.to);
            cables::bulbs(ends, deep, c, glass, &mut verts, &mut indices);
            for v in &verts {
                for k in 0..3 {
                    it.lo[k] = it.lo[k].min(v[k].into());
                    it.hi[k] = it.hi[k].max(v[k].into());
                }
            }
        }
        it.mesh = Some(Mesh::new(&verts, &indices));
        it.caster = Some(std::sync::Arc::new(caster));
        it.cut_out(None, self.textures.as_ref());
        // Scenery, as a Prop is: the filter of the path nodes leaves it.
        it.group = crate::filters::group::PROPS;
        it.id = hung.ids[0].clone();
        it.parked = hung.parked;
        let [r, g, b, a] = CABLE_2D;
        for (v, kind) in ViewKind::ALL.into_iter().enumerate() {
            let (a1, a2) = kind.axes();
            let at = |p: &fio_math::DVec3| [p[a1] as f32, p[a2] as f32];
            for w in line.windows(2) {
                let (p, q) = (at(&w[0]), at(&w[1]));
                if p != q {
                    it.segs[v].push(([p[0], p[1], q[0], q[1], r, g, b, a, 1.0], Role::Outline));
                }
            }
        }
        it.filtered = hidden_by(self.filter_mask, &self.filter_ids, self.filter_cordon, &it)
            || self.filter_ids.contains(&*hung.ids[1]);
        it
    }

    /// Whether the node the cable of `slot` starts from is selected.
    fn cable_selected(&self, slot: u32) -> bool {
        let at = self.things.get(slot as usize).and_then(Option::as_ref);
        at.is_some_and(|it| {
            let h = fio_world::Handle { slot, gen: it.gen };
            self.selected.contains(&ObjectRef::Thing(h))
        })
    }

    fn tint_cable(&mut self, slot: u32) {
        let selected = self.cable_selected(slot);
        if let Some((_, it)) = self.strung.get_mut(&slot) {
            it.selected = selected;
            self.pools.write(it);
        }
    }

    /// The cables drawn now, by the slot of the node each starts from: each
    /// as it hangs, and its triangles (for tests).
    pub fn cables_drawn(&self) -> impl Iterator<Item = (u32, &crate::cables::Hung, usize)> + '_ {
        let drawn = self.strung.iter().filter(|(_, (_, it))| Pools::on_3d(it));
        drawn.map(|(s, (h, it))| (*s, h, it.corners as usize / 3))
    }

    /// The items of the brushes in `rows`, each derived from its own record,
    /// on every core. `None`: it names a texture that is not loaded yet,
    /// which only [`Scene::update_with`] can load.
    fn derive(&self, world: &World, rows: &[usize]) -> Vec<Option<Derived>> {
        let (seams, smooth) = (&self.seams, &self.smooth);
        let tex = self.textures.as_ref();
        let solid = self.display == crate::brush_shapes::Display::SolidLit;
        let (editing, bubble) = (self.editing, &self.bubble);
        fio_par::map(rows, DERIVE_PARALLEL_MIN, |&row| {
            let rec = &world.brushes.records[row];
            let mut bounds = ([f64::MAX; 3], [f64::MIN; 3]);
            let mut missed = false;
            let mut look = |n: &str| match tex.and_then(|t| t.lookup(n)) {
                Some(found) => found,
                None => {
                    missed = true;
                    (crate::textures::MISSING, (1, 1))
                }
            };
            let texf = tex.map(|_| &mut look as crate::mapview::TextureOf);
            let slot = world.brushes.handle(row).slot;
            let mut it = derive_brush(
                rec,
                drawn_flags(world, row, editing, bubble),
                &mut bounds,
                texf,
                (slot, seams.get(slot), smooth),
                solid,
                editing && world.brushes.is_parked(row),
            );
            // A name the preload did not load: derived again here, loading it.
            (!missed).then(|| {
                it.cut_out(None, tex);
                it.group = crate::filters::brush_group(rec);
                (it, bounds)
            })
        })
    }

    /// The item of a brush derived apart, its bounds taken into the scene's.
    fn take_bounds(&mut self, (it, b): Derived) -> Item {
        for a in 0..3 {
            self.bounds.0[a] = self.bounds.0[a].min(b.0[a]);
            self.bounds.1[a] = self.bounds.1[a].max(b.1[a]);
        }
        it
    }

    /// What the brush in `row` would be derived from now, when an item it
    /// has is derived from just that: whether it is the one it shows, or
    /// the one it showed before it was hidden.
    fn held(&self, world: &World, row: usize) -> Option<Held> {
        let h = world.brushes.handle(row);
        let it = self
            .brushes
            .get(h.slot as usize)?
            .as_ref()
            .filter(|it| it.gen == h.gen)?;
        let now = Some((
            world.brushes.revision[row],
            drawn_flags(world, row, self.editing, &self.bubble),
        ));
        // One made without its 3D part will do while it is parked.
        let parked = self.editing && world.brushes.is_parked(row);
        let right = |it: &Item| it.made_of == now && (parked || !it.flat);
        if right(it) {
            return Some(Held::Drawn);
        }
        let shown = it.shown.as_ref()?;
        right(shown).then_some(Held::Shown)
    }

    /// Re-derive one object (or drop it when its slot is free) and write
    /// it; with `geometry` false and the same object cached, only re-tint.
    fn update(&mut self, world: &World, k: Key, geometry: bool) {
        self.update_with(world, k, geometry, None);
    }

    /// `update`, with the brush's item already derived (`rebuild_all`
    /// derives them on every core), noting whether its shadow caster is
    /// another now.
    fn update_with(&mut self, world: &World, k: Key, geometry: bool, pre: Option<Item>) {
        let had = match k {
            Key::Brush(s) => self.label_slots.contains(&s) || self.tag_slots[0].contains(&s),
            Key::Thing(s) => self.tag_slots[1].contains(&s),
        };
        if had {
            self.labels_seen = None;
        }
        let Key::Brush(slot) = k else {
            return self.update_item(world, k, geometry, pre);
        };
        let casters =
            |s: &Scene| [s.shadow_caster(slot), s.standing_caster(slot)].map(|c| c.cloned());
        let was = casters(self);
        self.update_item(world, k, geometry, pre);
        let now = casters(self);
        let same = |i: usize| match (&was[i], &now[i]) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same(0) {
            self.caster_changes.note(slot);
        }
        self.standing_version += u64::from(!same(1));
    }

    fn update_item(&mut self, world: &World, k: Key, geometry: bool, pre: Option<Item>) {
        let live = match k {
            Key::Brush(s) => world
                .brushes
                .slot_row(s)
                .map(|r| (r, world.brushes.handle(r))),
            Key::Thing(s) => world
                .things
                .slot_row(s)
                .map(|r| (r, world.things.handle(r))),
        };
        if let (Key::Thing(s), true) = (k, geometry) {
            let hidden_out = self.hidden_out;
            let others = self.bubble.thing_is_out(s);
            let out = |row| {
                others || (hidden_out || world.things.is_parked(row)) && hidden_light(world, row)
            };
            let live_light = live.filter(|(row, _)| !out(*row));
            let mut l = live_light.and_then(|(row, _)| light_of(world, row));
            // An emissive decal's.
            if let Some((row, _)) = live_light.filter(|(r, _)| &*world.things.kind[*r] == "decal") {
                let p = world.things.pos[row];
                let props = &world.things.props[row];
                l = match world.things.hidden(row) {
                    true => None,
                    false => self
                        .placed
                        .light_of([p.x, p.y, p.z], props, self.textures.as_mut()),
                };
            }
            // A Light's cookie (`cookie_of`): its image's id and shadow
            // floor in the row's spare float.
            if let (Some(r), Some((row, _))) = (l.as_mut(), live) {
                if &*world.things.kind[row] == "light" {
                    if let Some((path, floor)) = cookie_of(&world.things.props[row]) {
                        let id = match self.cookies.iter().position(|p| *p == path) {
                            Some(i) => i + 1,
                            None => {
                                self.cookies.push(path);
                                self.cookies.len()
                            }
                        };
                        r[11] = cookie_code(id, floor);
                    } else if let Some((way, code)) = spot_of(&world.things.props[row]) {
                        r[12..15].copy_from_slice(&way);
                        r[11] = code;
                    }
                }
            }
            let sh = l
                .and(live)
                .and_then(|(row, _)| crate::shadow_maps::light_shadow(&world.things.props[row]));
            let lamp = live.is_some_and(|(row, _)| &*world.things.kind[row] != "decal");
            if self.lights.set(s, l.map(|l| (l, sh, lamp))) {
                self.lights_version += 1;
            }
            let follows = |(row, _): (usize, _)| {
                let own = world.things.props[row].get(fio_sim::sky_cycle::FOLLOWS_SUN);
                own.is_some_and(Value::truthy)
            };
            let news = match l.and(live).is_some_and(follows) {
                true => self.sun_lamps.insert(s),
                false => self.sun_lamps.remove(&s),
            };
            self.lights_version += u64::from(news);
            let s = s as usize;
            // A PlayerStart changed, came or went: the map's look may have.
            let start = live.is_some_and(|(row, _)| &*world.things.kind[row] == "playerstart");
            if self.start_slots.len() <= s {
                self.start_slots.resize(s + 1, false);
            }
            if start || self.start_slots[s] {
                self.starts_version += 1;
            }
            self.start_slots[s] = start;
        }
        let (table, i) = self.table(k);
        if table.len() <= i {
            table.resize_with(i + 1, || None);
        }
        let Some((row, h)) = live else {
            if let Some(it) = table[i].take() {
                self.pools.drop_item(&it);
                if matches!(k, Key::Brush(_)) {
                    self.drawn -= usize::from(it.spans[0].is_some() && !it.parked);
                }
                if it.filtered {
                    let h = fio_world::Handle {
                        slot: i as u32,
                        gen: it.gen,
                    };
                    let o = match k {
                        Key::Brush(_) => ObjectRef::Brush(h),
                        Key::Thing(_) => ObjectRef::Thing(h),
                    };
                    self.note_filtered(o, false);
                }
            }
            return;
        };
        let obj = match k {
            Key::Brush(_) => ObjectRef::Brush(h),
            Key::Thing(_) => ObjectRef::Thing(h),
        };
        // What it is drawn by: while editing, its own flags, parked or not.
        let off;
        let (parked, own_hidden, flags) = match k {
            Key::Brush(_) => {
                let parked = self.editing && world.brushes.is_parked(row);
                off = self.editing && world.brushes.is_section_off(row)
                    || self.bubble.brush_is_out(h.slot);
                let flags = drawn_flags(world, row, self.editing, &self.bubble);
                (parked, false, flags)
            }
            Key::Thing(_) => {
                use fio_world::store::thing_flags::HIDDEN_ITSELF;
                let parked = self.editing && world.things.is_parked(row);
                off = self.editing && world.things.is_section_off(row)
                    || self.bubble.thing_is_out(h.slot);
                let own = world.things.flags[row] & HIDDEN_ITSELF != 0;
                (parked, own, 0)
            }
        };
        let held = match k {
            Key::Brush(_) if geometry => self.held(world, row),
            _ => None,
        };
        let (table, i) = self.table(k);
        let geometry = geometry && held != Some(Held::Drawn);
        let reuse = !geometry && matches!(&table[i], Some(it) if it.gen == h.gen);
        let mut placed = reuse;
        let counted = |it: &Item| it.spans[0].is_some() && !it.parked;
        let drawn = table[i].as_ref().is_some_and(counted);
        let mut it = if reuse {
            table[i].take().unwrap()
        } else {
            let mut old = table[i].take();
            let mut fresh = match k {
                // Shown again: as it was.
                Key::Brush(_) if held == Some(Held::Shown) => {
                    *old.as_mut().and_then(|o| o.shown.take()).unwrap()
                }
                Key::Brush(_) if pre.is_some() => {
                    self.rebuilt_last += 1;
                    pre.unwrap()
                }
                Key::Brush(_) => {
                    self.rebuilt_last += 1;
                    let rec = &world.brushes.records[row];
                    let mut resolve = self.textures.as_mut().map(|t| move |n: &str| t.resolve(n));
                    let tex = resolve.as_mut().map(|f| f as crate::mapview::TextureOf);
                    let meets = (h.slot, self.seams.get(h.slot), &self.smooth);
                    let mut it = derive_brush(
                        rec,
                        flags,
                        &mut self.bounds,
                        tex,
                        meets,
                        self.display == crate::brush_shapes::Display::SolidLit,
                        parked,
                    );
                    it.cut_out(None, self.textures.as_ref());
                    it.group = crate::filters::brush_group(rec);
                    it
                }
                Key::Thing(_) if world.things.hidden(row) && !(parked && !own_hidden) => {
                    // Hidden (Edit > Hide Selected): drawn nowhere.
                    empty_item()
                }
                Key::Thing(_) => {
                    let p = world.things.pos[row];
                    let kind = &world.things.kind[row];
                    let (group, bits) = self.thing_class(kind, &world.things.props[row]);
                    // The sprite and model passes draw it from the entity
                    // table, the Effects pass an Effect (`effects`), the
                    // decals' pass a Decal (`placed`), the marks' a Portal
                    // (its outline); a path node is a cube.
                    let sprite = fio_sim::entity_rows::render_kind(bits, false, true)
                        & (fio_sim::entity_rows::KIND_SPRITE | fio_sim::entity_rows::KIND_MODEL)
                        != 0
                        || &**kind == fio_sim::explosions::effects::EFFECT_KIND
                        || &**kind == fio_editor::decal_edit::KIND
                        || &**kind == "portal";
                    // What Play would draw it with: nothing makes its
                    // marker an editor-only one, hidden while playing.
                    let editor_only = fio_sim::entity_rows::render_kind(bits, false, false) == 0;
                    let mut it = derive_thing(kind, [p.x, p.y, p.z], !sprite, editor_only);
                    it.group = group;
                    it.tag = tag_of(
                        &world.things.props[row],
                        crate::hierarchy_menu::THING_TAG_KEY,
                    );
                    it
                }
            };
            if matches!(k, Key::Brush(_)) {
                if self.radiosity {
                    let mesh = fresh.mesh.take();
                    fresh.wear_skin(mesh.as_ref());
                    fresh.mesh = mesh;
                }
                fresh.made_of = Some((world.brushes.revision[row], flags));
            }
            match old {
                // The same object: keep its spans (rewritten in place if it fits).
                Some(mut old) if old.gen == h.gen => {
                    fresh.spans[1..].copy_from_slice(&old.spans[1..]);
                    // Hidden, by nothing but its flags: kept for when it
                    // shows again. Hidden still, what was kept is.
                    let content = |it: &Item| it.made_of.map(|(content, _)| content);
                    if content(&fresh).is_some() && content(&old) == content(&fresh) {
                        // Where it is and what it is called, no less.
                        placed = true;
                        fresh.id = std::mem::take(&mut old.id);
                        (fresh.lo, fresh.hi, fresh.home) = (old.lo, old.hi, old.home);
                    }
                    let hidden = |it: &Item| it.made_of.is_some_and(|(_, f)| f & bf::HIDDEN != 0);
                    if hidden(&fresh) && content(&old) == content(&fresh) {
                        if hidden(&old) {
                            fresh.shown = old.shown.take();
                            fresh.left = old.left;
                        } else {
                            old.spans[1..].fill(None);
                            (old.posed_caster, old.posed_at) = (None, None);
                            self.pools.write_pose(&mut old, None);
                            self.pools.write_row(&old, false);
                            self.pools.note_laid(&mut old, false);
                            fresh.shown = Some(Box::new(old));
                        }
                    } else {
                        // Derived again: where it was in the 3D tables too,
                        // if there is room.
                        fresh.left = old.left;
                        let room = |s: Option<Span>, n: usize| {
                            n > 0 && s.is_some_and(|s| n <= s.cap as usize)
                        };
                        if fresh.mesh.as_ref().is_some_and(|m| {
                            room(old.spans[0], m.corners.len()) && room(old.faces, m.faces.len())
                        }) {
                            (fresh.spans[0], fresh.laid) = (old.spans[0].take(), old.laid.take());
                            (fresh.faces, fresh.object) = (old.faces.take(), old.object.take());
                        }
                        self.pools.drop_3d(&old);
                    }
                }
                // A different object held this slot: retire its spans.
                Some(old) => {
                    self.pools.drop_item(&old);
                    if old.filtered {
                        let h = fio_world::Handle {
                            slot: h.slot,
                            gen: old.gen,
                        };
                        let o = match k {
                            Key::Brush(_) => ObjectRef::Brush(h),
                            Key::Thing(_) => ObjectRef::Thing(h),
                        };
                        self.note_filtered(o, false);
                    }
                }
                None => {}
            }
            fresh.gen = h.gen;
            fresh
        };
        it.selected = self.selected.contains(&obj);
        it.parked = parked;
        it.off = off;
        if matches!(k, Key::Brush(_)) && it.mirror.is_some() {
            self.mirror_slots.insert(h.slot);
        }
        if !placed {
            // What the visgroups and the cordon go by.
            match k {
                Key::Brush(_) => {
                    it.id = world.brushes.ids[row].clone();
                    let rec = &world.brushes.records[row];
                    (it.lo, it.hi) = if world.brushes.is_away(row) {
                        // Parked and on the disk (disk streaming): its box.
                        let (p, s) = (world.brushes.pos[row], world.brushes.size[row]);
                        let half = |a: f64| a.abs() / 2.0;
                        (
                            [p.x - half(s.x), p.y - half(s.y), p.z - half(s.z)],
                            [p.x + half(s.x), p.y + half(s.y), p.z + half(s.z)],
                        )
                    } else {
                        fio_editor::pick::brush_bounds(rec)
                    };
                    it.home = fio_geometry::placement::is_dynamic(rec).then(|| {
                        let b = fio_geometry::placement::authored_box(rec, &brush::Solve);
                        [b[0], b[1], b[2]]
                    });
                }
                Key::Thing(_) => {
                    it.id = world.things.ids[row].clone();
                    let p = world.things.pos[row];
                    it.lo = [p.x, p.y, p.z];
                    it.hi = it.lo;
                }
            }
        }
        if it.label.is_some() {
            self.label_slots.insert(h.slot);
            self.labels_seen = None;
        }
        if it.tag.is_some() {
            self.tag_slots[usize::from(matches!(k, Key::Thing(_)))].insert(h.slot);
            self.labels_seen = None;
        }
        it.filtered = hidden_by(self.filter_mask, &self.filter_ids, self.filter_cordon, &it);
        self.note_filtered(obj, it.filtered);
        self.pools.write(&mut it);
        if let Key::Brush(s) = k {
            self.drawn += usize::from(counted(&it));
            self.drawn -= usize::from(drawn);
            if it.home.is_some() {
                self.pose_due.push(s);
            }
        }
        let (table, i) = self.table(k);
        table[i] = Some(it);
    }

    /// An entity's filter group and `_entity_class_bits`: its class (by
    /// the editor's registry).
    fn thing_class(&mut self, kind: &str, props: &Map) -> (u8, u16) {
        use fio_sim::entity_rows::{class_bits, class_of};
        let reg = self
            .registry
            .get_or_insert_with(|| fio_editor::default_registry(None));
        let class = class_of(reg, kind, props);
        let bits = class_bits(&class, props);
        (crate::filters::entity_group(&class, bits), bits)
    }

    /// Bring the views' marks up to date (after [`Scene::sync_entities_picked`],
    /// whose table says where the models are). `groups` moves when the
    /// visgroups change.
    pub fn sync_marks(&mut self, world: &mut World, selection: &[ObjectRef], groups: u64) -> bool {
        let _stage = fio_prof::tally::within("marks");
        self.marks.sync(
            world,
            crate::view_marks::Sources {
                table: &self.entities,
                models: self.models.as_ref(),
                textures: self.textures.as_mut(),
                selection,
                filtered: &self.filtered,
                filtered_version: self.filtered_version,
                groups_version: groups,
            },
        )
    }

    /// The 3D view's aids, after [`Scene::sync_marks`].
    pub fn sync_aids(&mut self, world: &World, want: &crate::view_aids::Want<'_>) -> bool {
        let _stage = fio_prof::tally::within("aids");
        fio_prof::tally::rows(want.selection.len());
        self.aids.sync(world, &self.marks, want)
    }

    /// Load what Play will want at any moment ([`crate::sprites::Sprites::precache`]).
    pub fn precache(&mut self, world: &World) {
        if let Some(t) = self.textures.as_mut() {
            crate::sprites::Sprites::precache(world, &self.looks, t);
        }
        self.precache_swaps(world);
    }

    /// What a LogicSwap may bring at any moment.
    fn precache_swaps(&mut self, world: &World) {
        use fio_sim::swaps::File;
        let files = fio_sim::swaps::files(world);
        let (mut textures, mut decals) = (Vec::new(), Vec::new());
        for file in files.into_iter().flat_map(|(_, files)| files) {
            match file {
                File::Model(path) => {
                    if let Some(m) = self.models.as_mut() {
                        m.cache.request(&path);
                    }
                }
                File::Texture(name) => textures.push(name),
                File::Decal(name) => {
                    let name = name.rsplit(['/', '\\']).next();
                    decals.push(name.unwrap_or_default().to_string());
                }
                // (Read with its model.)
                File::Skin(_) => {}
            }
        }
        if let Some(t) = self.textures.as_mut() {
            t.preload(textures.iter().map(String::as_str));
            if !decals.is_empty() {
                self.placed.precache(decals, t);
            }
        }
    }

    /// What is still loading, in words, and how much of it has come (0 to
    /// 1). None: everything asked for is here.
    pub fn waiting(&self) -> Option<(String, f32)> {
        let say = |what: &str, (come, of, last): (usize, usize, &str)| {
            let file = last.rsplit(['/', '\\']).next().unwrap_or_default();
            let last = if file.is_empty() {
                String::new()
            } else {
                format!(": {file}")
            };
            (
                format!("Loading {what} {come} of {of}{last}"),
                come as f32 / of.max(1) as f32,
            )
        };
        // (The pictures were asked for first, and the same workers read both.)
        let pictures = self
            .textures
            .as_ref()
            .and_then(|t| t.progress())
            .map(|p| say("pictures", p));
        pictures.or_else(|| {
            self.models
                .as_ref()?
                .cache
                .progress()
                .map(|p| say("models", p))
        })
    }

    /// Refresh entity rendering without a console-picked target.
    pub fn sync_entities(
        &mut self,
        world: &World,
        session: Option<&fio_sim::session::PlaySession>,
        eye: [f64; 3],
    ) -> bool {
        self.sync_entities_picked(world, session, eye, None)
    }

    /// Refresh the entity table and draw the optional console-picked entity
    /// with the same orange highlight as a regular scene selection.
    pub fn sync_entities_picked(
        &mut self,
        world: &World,
        session: Option<&fio_sim::session::PlaySession>,
        eye: [f64; 3],
        picked: Option<ObjectRef>,
    ) -> bool {
        let stage = fio_prof::tally::within("entity table");
        let play = session.is_some();
        let toggled = self.entities_play != Some(play);
        if self.things_full {
            self.entities.begin_frame(world, session);
        } else if toggled
            || !self.thing_changes.is_empty()
            || self.entities.runtime_pending(session)
        {
            self.thing_changes.sort_unstable();
            self.thing_changes.dedup();
            self.entities
                .begin_frame_changes(world, session, &self.thing_changes);
        }
        drop(stage);
        let stage = fio_prof::tally::within("placed decals");
        // The Effects read the same journal (at `sync_effects`).
        self.effects
            .note_changes((!self.things_full).then_some(&self.thing_changes[..]));
        self.placed
            .note_changes((!self.things_full).then_some(&self.thing_changes[..]));
        if self.placed_seen != self.filtered_version {
            self.placed_seen = self.filtered_version;
            self.placed.note_changes(None);
        }
        let filtered = &self.filtered;
        self.placed.sync(
            world,
            play,
            (&self.selected, self.selected_version),
            |o| !filtered.contains(&o),
            self.textures.as_mut(),
        );
        let motion = session.map(|s| &s.motion);
        self.placed.place(motion);
        drop(stage);
        let stage = fio_prof::tally::within("lights that move");
        self.place_lights(world, session);
        drop(stage);
        let stage = fio_prof::tally::within("probes");
        self.sync_probes(world);
        drop(stage);
        self.things_full = false;
        self.thing_changes.clear();
        self.entities_play = Some(play);
        let picked_slot = match picked {
            Some(ObjectRef::Thing(h)) => self.entities.row(h).map(|row| row as u32),
            _ => None,
        };
        let stage = fio_prof::tally::within("pickup lights");
        self.sync_pickup_lights(world, play);
        drop(stage);
        let _stage = fio_prof::tally::within("sprites");
        let textures = &mut self.textures;
        if let Some(t) = textures.as_mut() {
            let images = self.sprites.pending_images(&self.entities);
            if !images.is_empty() {
                let shown = t
                    .shown_first
                    .then(|| crate::sprites::Sprites::shown_images(&self.entities));
                t.preload_paths_some_now(images.iter().map(String::as_str), |p| {
                    shown.as_ref().is_none_or(|s| s.contains(p))
                });
            }
        }
        let sight = session.map(|s| {
            move |a: [f64; 3], b: [f64; 3]| {
                let v = |p: [f64; 3]| fio_math::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
                s.grid.has_line_of_sight(v(a), v(b), true)
            }
        });
        let frame = crate::sprites::PickupFrame {
            clock: session.map_or(0.0, |s| s.drawn_pickup_clock()),
            lights: &self.pickup_lights,
            sight: sight
                .as_ref()
                .map(|f| f as &dyn Fn([f64; 3], [f64; 3]) -> bool),
        };
        if let Some(t) = textures.as_mut() {
            self.sprites.load_walks(t);
            self.sprites.sink(t, session.map(|s| s.render_clock()));
        }
        self.sprites
            .step_walkers(&self.entities, session.map(|s| s.render_clock()));
        // The players: as the camera shows them, then as each mirror and
        // each portal's view does.
        let now = session.map_or(0.0, |s| s.render_clock());
        let count = session.map_or(0, |s| s.players.len());
        // Whose eyes `eye` is.
        let me = session.map_or(0, |s| s.seat());
        let split = session.is_some_and(|s| s.split());
        let looks: Vec<_> = (0..count.max(2))
            .map(|p| {
                let said = session.and_then(|s| s.character(world, p));
                let own = self.chosen.get(p).unwrap_or(&self.looks[p.min(1)]);
                said.map_or(*own, |c| crate::monster_looks::Look::of(&c))
            })
            .collect();
        let figure = |player: usize, body: Body| Figure {
            player: player as u32,
            body,
            look: looks[player.min(looks.len() - 1)],
            trail: session.is_some_and(|s| s.players.get(player).is_some_and(|p| p.trail)),
        };
        // Each player as everyone else and every mirror sees them, and as
        // their own camera shows them (Third Person, Overhead).
        let seen = |i: usize| session.and_then(|s| s.body_seen(i)).map(|b| figure(i, b));
        let own = |i: usize| {
            let there = session.filter(|_| i < count);
            there.and_then(|s| s.view_of(i).body).map(|b| figure(i, b))
        };
        let others: Vec<Figure> = (0..count).filter_map(seen).collect();
        let view_of = |i: usize| {
            let rest = others.iter().filter(move |f| f.player != i as u32).cloned();
            own(i).into_iter().chain(rest).collect::<Vec<_>>()
        };
        // Those who fly, among whom the table says moved.
        let moved = self.flown.and_then(|v| self.entities.changes_since(v));
        self.flown = Some(self.entities.version());
        let rows = match (moved, session) {
            (_, None) => Vec::new(),
            (Some(moved), _) => moved.to_vec(),
            (None, _) => (0..self.entities.count() as u32).collect(),
        };
        let entities = &self.entities;
        let monsters = rows.into_iter().filter_map(|row| {
            a_flyer(entities, row as usize)?;
            let h = entities.handle(row as usize)?;
            Some(Who::Monster(h.slot, h.gen))
        });
        // (And whoever walks and was given a trail.)
        let given = entities.worn().filter(|w| w.1).filter_map(|w| {
            let walks = a_flyer(entities, w.0).is_none();
            let h = entities
                .handle(w.0)
                .filter(|_| walks && session.is_some())?;
            Some(Who::Monster(h.slot, h.gen))
        });
        let players = others.iter().map(|f| Who::Player(f.player));
        self.effects.trails.sync(
            monsters.chain(given).chain(players),
            |who| flyer(entities, &self.sprites, &others, who),
            now,
            &[eye, self.eye2.unwrap_or(eye)],
        );
        let own_eyes = [me, 1].map(|i| own(i).is_none());
        self.sprites
            .set_players(&view_of(me), eye, now, textures.as_mut());
        // Each player's eye, and the pairs it looks through.
        let mut through = Vec::new();
        self.sprites.portal_second = 0;
        if session.is_some() {
            let pairs = |player: u32, eye| {
                let pairs = crate::portal_views::eyes(&self.portals, eye);
                pairs
                    .into_iter()
                    .map(move |(pair, from)| (player, pair, from))
            };
            through.extend(pairs(0, eye));
            self.sprites.portal_second = through.len();
            through.extend(self.eye2.into_iter().flat_map(|eye| pairs(1, eye)));
        }
        self.lights.through.clear();
        (self.lights.through).extend(through.iter().map(|(_, _, from)| *from));
        let mut views: Vec<_> = self
            .mirrors
            .nodes
            .iter()
            .map(|n| (n.eye, others.clone()))
            .collect();
        for (player, pair, from) in &through {
            let mut seen = others.clone();
            // `glasses`: a mirror of who looks in from their own eyes.
            if self.portals[pair.0].glasses && own_eyes[*player as usize] {
                let place = if split { *player } else { me as u32 };
                if let Some(me) = seen.iter_mut().find(|f| f.player == place) {
                    me.body = crate::portal_views::reflected(&self.portals, *pair, &me.body);
                }
            }
            views.push((*from, seen));
        }
        self.sprites.portal_views.clear();
        self.sprites
            .portal_views
            .extend(through.iter().map(|(_, pair, _)| *pair));
        // The second player's own view.
        if let Some(eye) = self.eye2 {
            views.push((eye, view_of(1)));
        }
        self.sprites.set_views(&views, now, textures.as_mut());
        // (By row, of which there are new ones now and then.)
        let watched = self.watched;
        let key = (self.filtered_version, self.entities.rows_version(), watched);
        if self.left_out_seen != key {
            self.left_out_seen = key;
            fio_prof::tally::rows(self.filtered.len());
            let row = |o: &ObjectRef| {
                if let ObjectRef::Thing(h) = o {
                    self.entities.row(*h)
                } else {
                    None
                }
            };
            let rows = self
                .filtered
                .iter()
                .filter_map(row)
                .chain(watched.and_then(|h| self.entities.row(h)))
                .map(|r| r as u32)
                .collect();
            self.sprites.leave_out(&rows);
            if let Some(m) = self.models.as_mut() {
                m.leave_out(&rows);
            }
        }
        self.entities.fade_by_sight(eye, now, play);
        let sprites = self.sprites.update_with_pick(
            &self.entities,
            play,
            eye,
            Some(&frame),
            picked_slot,
            |p| textures.as_mut()?.resolve_path(p),
        );
        self.sprites.update_play(session, &self.entities, |p| {
            textures.as_mut()?.resolve_path(p)
        });
        if let Some(models) = self.models.as_mut() {
            models.update_picked(
                &self.entities,
                play,
                eye,
                self.textures.as_mut(),
                picked_slot,
            );
        }
        sprites
    }

    /// The lights the pickups are lit by (`light_slots`: the entities'
    /// lights, less the hidden ones in Play, the Effects', the armed
    /// projectiles' and the emissive brushes'): those that changed.
    fn sync_pickup_lights(&mut self, world: &World, play: bool) {
        let things = &world.things;
        let to = &mut self.pickup_lights;
        let of = |l: &crate::light_table::Light| {
            crate::sprites::PickupLight::of_row(&l.row, l.shadow.is_some())
        };
        // (Where the scene leaves the hidden lights out itself, that one was
        // hidden is news of the lights'. Else each is asked.)
        let ask = play && !self.hidden_out;
        let seen = std::mem::replace(
            &mut self.pickup_lights_seen,
            Some(PickupSeen {
                things: self.lights.changes.version(),
                asked: ask.then(|| self.entities.version()),
                effects: self.effects.lights_version,
                rockets: self.sprites.rocket_lights_version,
                aux: self.aux_lights.changes.version(),
            }),
        );
        let now = self.pickup_lights_seen.as_ref().expect("just set");
        if seen.as_ref() == Some(now) {
            return;
        }
        let changes = seen
            .as_ref()
            .filter(|s| s.asked.is_none() && !ask)
            .and_then(|s| self.lights.changes.since(s.things));
        let all = changes.is_none();
        // (A portal's beam is no lamp: a pick-up would be lit beside it too.)
        let shows = |l: &&crate::light_table::Light| {
            !crate::portal_lights::is_portal(&l.row)
                && !(ask && things.slot_row(l.slot).is_some_and(|r| things.hidden(r)))
        };
        match changes {
            Some(slots) => {
                for &slot in slots {
                    to.set_thing(slot, self.lights.get(slot).filter(shows).map(of));
                }
            }
            None => {
                to.clear();
                for l in self.lights.iter().filter(shows) {
                    to.set_thing(l.slot, Some(of(l)));
                }
            }
        }
        let same = |f: fn(&PickupSeen) -> u64| !all && seen.as_ref().map(f) == Some(f(now));
        if !same(|s| s.effects) {
            to.set_effects(&self.effects.lights, |slot| {
                self.lights.get(slot).filter(shows).map(of)
            });
        }
        if !same(|s| s.rockets) {
            to.set_rockets(&self.sprites.rocket_lights);
        }
        let aux = &self.aux_lights;
        let moved = seen.as_ref().filter(|_| !all);
        match moved.and_then(|s| aux.changes.since(s.aux)) {
            Some(rows) => {
                for &i in rows {
                    let i = i as usize;
                    to.set_aux_row(aux.ids[i], &aux.rows[i]);
                }
            }
            None => to.set_aux(&aux.ids, &aux.rows),
        }
    }

    /// The ReflectionProbes (`_probe_slots`; `get_radius`): those the table
    /// wrote and the things journal named (a radius is no column of the
    /// table's), or all when the rows were numbered anew.
    fn sync_probes(&mut self, world: &World) {
        let t = &self.entities;
        let things = &world.things;
        let read = |row: usize| {
            if t.class_bits(row) & fio_sim::entity_rows::ENT_PROBE == 0 {
                return None;
            }
            let at = things.row(t.handle(row)?)?;
            let radius = things.props[at]
                .get("radius")
                .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
            Some(crate::water_joins::Probe {
                pos: things.pos[at].to_array(),
                radius: radius.filter(|r| r.is_finite()).unwrap_or(512.0).max(16.0),
            })
        };
        let seen = self.probes_seen.replace(t.version());
        let written = seen.and_then(|v| t.changes_since(v));
        let Some(written) = written.filter(|_| !self.things_full) else {
            let found = (0..t.count()).filter_map(|r| Some((r as u32, read(r)?)));
            (self.probe_rows, self.probes) = found.unzip();
            return;
        };
        let named = self.thing_changes.iter();
        let named = named.filter_map(|&slot| t.row(things.handle(things.slot_row(slot)?)));
        for row in named.chain(written.iter().map(|&row| row as usize)) {
            let at = self.probe_rows.binary_search(&(row as u32));
            match (at, read(row)) {
                (Ok(i), Some(p)) => self.probes[i] = p,
                (Ok(i), None) => {
                    self.probe_rows.remove(i);
                    self.probes.remove(i);
                }
                (Err(i), Some(p)) => {
                    self.probe_rows.insert(i, row as u32);
                    self.probes.insert(i, p);
                }
                (Err(_), None) => {}
            }
        }
    }

    /// Whether models are still on their way.
    pub fn models_coming(&self) -> bool {
        self.models.as_ref().is_some_and(|m| m.cache.loading())
    }

    /// Between two frames: the models that have come ask for their pictures.
    /// (They are drawn from the next `sync_entities`.)
    pub fn take_models(&mut self) {
        if let Some(m) = self.models.as_mut() {
            m.take(&self.entities, self.textures.as_mut());
        }
    }

    /// Whether textures, models or terrain are still on their way.
    pub fn arriving(&self) -> bool {
        self.textures.as_ref().is_some_and(|t| t.loading())
            || self.models.as_ref().is_some_and(|m| m.cache.loading())
            || self.terrain.loading()
    }

    /// The mirror faces drawn, where their brushes are now.
    pub(crate) fn mirror_triangles(&mut self) -> Vec<crate::mirror_views::Tri> {
        fio_prof::tally::rows(self.mirror_slots.len());
        let mut out = Vec::new();
        let (brushes, tables) = (&self.brushes, self.pools.tables());
        self.mirror_slots.retain(|&slot| {
            let item = brushes.get(slot as usize).and_then(Option::as_ref);
            let Some((it, fade)) = item.and_then(|it| Some((it, it.mirror?))) else {
                return false;
            };
            if let Some(s) = it.spans[0] {
                let pose = it.posed_at.as_ref().zip(it.home);
                let pose = pose.map(|(rt, home)| crate::see_through::Pose::new(home, rt));
                for t in (s.start as usize..(s.start + s.cap) as usize).step_by(3) {
                    if tables.shown(t) && tables.is_mirror(t) {
                        let corner = |at: usize| {
                            let c = &tables.corners[at];
                            let n = tables.faces[c.face as usize].normal;
                            let mut v = [c.pos[0], c.pos[1], c.pos[2], n[0], n[1], n[2]];
                            if let Some(pose) = &pose {
                                pose.vertex(&mut v, true);
                            }
                            ([v[0], v[1], v[2]], [v[3], v[4], v[5]])
                        };
                        out.push(([corner(t), corner(t + 1), corner(t + 2)], fade));
                    }
                }
            }
            true
        });
        out
    }

    /// The Lights that move (on a path, on a mover, with an actor) shine from
    /// where [`fio_sim::motion`] has them, those on their way to another
    /// colour in what they have come to ([`fio_sim::colour_fades`]), and those
    /// that have come from where they are, as they are.
    fn place_lights(&mut self, world: &World, session: Option<&fio_sim::session::PlaySession>) {
        let mut was = std::mem::take(&mut self.lights_placed);
        let mut changed = false;
        let moved = session.into_iter().flat_map(|s| s.motion.things());
        let moved = moved.map(|(h, d)| (h.slot, d.shift));
        let carried = std::mem::take(&mut self.carried_lights);
        for (slot, shift) in moved.chain(carried.iter().copied()) {
            changed |= self.draw_light(&mut was, slot, |row| {
                for k in 0..3 {
                    row[k] += shift[k] as f32;
                    row[8 + k] += shift[k] as f32;
                }
            });
        }
        self.carried_lights = carried;
        for (h, from, part) in session.into_iter().flat_map(|s| s.colour_fades()) {
            if world.things.row(h).is_none() {
                continue;
            }
            changed |= self.draw_light(&mut was, h.slot, |row| {
                for k in 0..3 {
                    row[4 + k] = from[k] + (row[4 + k] - from[k]) * part;
                }
            });
        }
        for (slot, (drawn, of)) in was {
            if self.lights.get(slot).is_some_and(|l| l.row == drawn) {
                changed |= self.lights.set(slot, Some((of.row, of.shadow, of.lamp)));
            }
        }
        self.lights_version += u64::from(changed);
    }

    /// Draw the light in `slot` as `how` makes its row, on top of what this
    /// frame has made of it already; `was`: the last frame's
    /// [`Scene::lights_placed`]. Returns whether it is drawn otherwise.
    fn draw_light(
        &mut self,
        was: &mut BTreeMap<u32, (LightRow, crate::light_table::Light)>,
        slot: u32,
        how: impl FnOnce(&mut LightRow),
    ) -> bool {
        // (What shines out of a portal that moves goes by the portal's row.)
        let own = |l: &&crate::light_table::Light| !crate::portal_lights::is_portal(&l.row);
        let Some(&now) = self.lights.get(slot).filter(own) else {
            return false;
        };
        let (mut row, of) = match self.lights_placed.get(&slot) {
            Some(&placed) => placed,
            // (One read again since is as it is already.)
            None => match was.remove(&slot) {
                Some((drawn, of)) if drawn == now.row => (of.row, of),
                _ => (now.row, now),
            },
        };
        how(&mut row);
        self.lights_placed.insert(slot, (row, of));
        self.lights.set(slot, Some((row, of.shadow, of.lamp)))
    }

    /// Play's portals for this frame (`EntityTable`'s portal columns):
    /// none outside Play. `portals_version` moves only when a row changed
    /// (a fade, a carried portal, an edit of its look).
    pub fn sync_portals(&mut self, world: &World, session: Option<&fio_sim::session::PlaySession>) {
        let _stage = fio_prof::tally::within("portals");
        let mut rows = Vec::new();
        if let Some(s) = session {
            crate::portal_views::rows_of(
                world,
                &s.portals,
                Some(&s.motion),
                &mut self.portal_looks,
                &mut rows,
            );
        }
        if rows != self.portals {
            self.portals = rows;
            self.portals_version += 1;
        }
    }

    /// The light Play's portals give, seen from `eye` (`portal_lights`),
    /// their rims' for those in view ([`Scene::portals_in_view`]). After the
    /// lamps, the entities (which say what is near enough to be seen through)
    /// and the screens' lights. Nothing where no portal is to give any.
    pub fn sync_portal_lights(
        &mut self,
        session: Option<&fio_sim::session::PlaySession>,
        eye: [f64; 3],
    ) {
        let _stage = fio_prof::tally::within("portal lights");
        let near = self.sprites.portal_views.as_slice();
        let frame = crate::portal_lights::Frame {
            rows: &self.portals,
            rows_version: self.portals_version,
            in_view: &self.portals_in_view,
            open: near,
            eye,
            others: &self.aux_lights.rows,
            others_version: self.aux_lights.version,
            clock: session.map_or(0.0, |s| s.render_clock()),
        };
        let changed = self.portal_lights.sync(&frame, &mut self.lights);
        self.lights_version += u64::from(changed);
    }

    /// The light of the shots that just went off, where it is dark
    /// (`muzzle_lights`), seen from `eye` looking `ahead`.
    pub fn sync_muzzle_lights(
        &mut self,
        world: &World,
        session: Option<&fio_sim::session::PlaySession>,
        eye: [f64; 3],
        ahead: [f64; 3],
    ) {
        let on = self.graphics.on(crate::graphics::Knob::MuzzleLight);
        let Some(s) = session.filter(|_| on) else {
            self.muzzle_lights.clear();
            return;
        };
        let _stage = fio_prof::tally::within("muzzle lights");
        let v = |p: [f64; 3]| fio_math::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        // (Light comes in through a pane, and past what nobody sees.)
        let glass = |h: fio_world::Handle| {
            let row = world.brushes.row(h);
            row.map(|row| &world.brushes.records[row]).is_some_and(|r| {
                let shader = r.get("shader").and_then(|v| v.as_str());
                matches!(shader, Some("Glass" | "Glow" | "Fog" | "Water"))
            })
        };
        self.muzzle_lights.sync(&crate::muzzle_lights::Frame {
            flashes: &s.monsters.combat.flashes,
            clock: s.render_clock(),
            eye,
            ahead,
            lights: &self.lights,
            others: &self.aux_lights.rows,
            sun: self.look.sun.map(|sun| sun.dir),
            sight: &|a, b| s.grid.sight_past(v(a), v(b), true, glass),
        });
    }

    /// The Effects for a frame at `now` (Play's render clock, or the
    /// editor's), seen from `eye`: rows read again where the journal named
    /// an Effect, instance rows made again where they changed, the lights.
    pub fn sync_effects(
        &mut self,
        world: &World,
        session: Option<&fio_sim::session::PlaySession>,
        eye: [f64; 3],
    ) {
        let _stage = fio_prof::tally::within("effects");
        let now = match session {
            Some(s) => s.render_clock(),
            None => self.effects.editor_clock(),
        };
        self.effects
            .sync(world, session, eye, now, self.textures.as_mut());
    }

    /// The look the 3D view is finished with: in Play with a sky cycle, its
    /// moment (`render_state.sky_cycle`: the frame's HD sky and Classic
    /// tint); otherwise the map's own HD sky (`hd_sky_settings`). Re-made
    /// only when the cycle's look or a PlayerStart changed; `look_version`
    /// moves only when the result differs. Call after [`Scene::sync`].
    pub fn sync_look(
        &mut self,
        world: &World,
        session: Option<&fio_sim::session::PlaySession>,
    ) -> bool {
        let _stage = fio_prof::tally::within("look and sky");
        let cycle = session.map(|s| &s.sky_cycle).filter(|c| c.active());
        let key = match cycle {
            Some(c) => (true, c.look_version(), self.picture),
            None => (false, self.starts_version, self.picture),
        };
        if self.look_key == Some(key) {
            return false;
        }
        self.look_key = Some(key);
        let mut look = match cycle.and_then(|c| c.frame()) {
            Some(f) => match f.hd_sky.as_ref() {
                Some(hd) => crate::hd::Look::new(hd, f.classic_tint),
                None => crate::hd::Look {
                    classic_tint: f.classic_tint.map(|c| c.map(|v| v as f32)),
                    ..Default::default()
                },
            },
            None => crate::hd::Look::new(&fio_sim::hd_sky::map_sky(world), None),
        };
        look = self.picture.of(look);
        look.clouds = look
            .clouds
            .filter(|_| self.graphics.on(crate::graphics::Knob::Clouds));
        if look == self.look {
            return false;
        }
        self.look = look;
        self.look_version += 1;
        true
    }

    /// Draw the brushes Play moves where they are now: each mover, door and
    /// brush body carried from its authored centre to its runtime transform,
    /// which is written beside its row in the 3D tables (`runtime`: `None` while editing), as Python's
    /// renderer draws a render-table row from its `bounds` centre and `rot`
    /// (`model_matrices`: `centre + R (p - home)`). Those the runtime names
    /// as moved since the last call are looked at, and those written since as
    /// authored; no other. A brush back home (Stop) is drawn as authored
    /// again. Returns whether anything was written. Call after
    /// [`Scene::sync`].
    pub fn sync_brush_poses(
        &mut self,
        world: &World,
        runtime: Option<&dyn fio_physics::MoverRuntime>,
    ) -> bool {
        let _stage = fio_prof::tally::within("brush poses");
        // Glass and water are drawn by their own passes.
        let mut wrote = self.see_through.pose(world, runtime);
        if self.wants_edges() {
            self.edges.pose(world, runtime);
        }
        let mut slots = std::mem::take(&mut self.pose_due);
        match self.pose_seen.look(runtime) {
            Moved::These(moved) => slots.extend(moved.iter().map(|h| h.slot)),
            // Play has begun, or ended.
            Moved::Any if runtime.is_some() => slots.extend(0..self.brushes.len() as u32),
            Moved::Any => slots.extend(&self.posed),
        }
        slots.sort_unstable();
        slots.dedup();
        self.poses_looked = slots.len();
        fio_prof::tally::rows(slots.len());
        let (mut mirrors, mut carried) = (false, Vec::new());
        for slot in slots {
            let item = self.brushes.get_mut(slot as usize);
            let Some(it) = item.and_then(Option::as_mut) else {
                self.posed.remove(&slot);
                continue;
            };
            let Some(home) = it.home else {
                self.posed.remove(&slot);
                continue;
            };
            let h = fio_world::Handle { slot, gen: it.gen };
            let rt = runtime
                .filter(|_| world.brushes.row(h).is_some())
                .and_then(|r| r.runtime(h));
            let Some(rt) = rt else {
                if self.posed.remove(&slot) {
                    mirrors |= it.mirror.is_some();
                    // Back where it was authored.
                    (it.posed_caster, it.posed_at) = (None, None);
                    self.pools.write_pose(it, None);
                    self.caster_changes.note(slot);
                    wrote = true;
                }
                continue;
            };
            // A door that stands open, a body come to rest: as it was drawn
            // last, its shadow too (a new caster would have every light that
            // sees it draw its faces again).
            if it.posed_at == Some(rt) {
                continue;
            }
            // (What lies on it goes along.)
            let was = it.posed_at.map_or(home, |r| r.centre);
            let by: [f64; 3] = std::array::from_fn(|k| rt.centre[k] - was[k]);
            let at = |c: [f64; 3]| std::array::from_fn(|k| c[k] + was[k] - home[k]);
            carried.push((at(it.lo), at(it.hi), by));
            let pose = crate::see_through::Pose::new(home, &rt);
            // Its shadow goes with it (a new caster: the shadow pass places
            // it again).
            it.posed_caster = it
                .caster
                .as_ref()
                .map(|c| std::sync::Arc::new(c.posed(&pose)));
            self.pools.write_pose(it, Some(pose.rows()));
            it.posed_at = Some(rt);
            mirrors |= it.mirror.is_some();
            self.caster_changes.note(slot);
            self.posed.insert(slot);
            wrote = true;
        }
        self.sprites.carry(&carried);
        if wrote {
            // (No mirror among them: those there are stand.)
            if !mirrors && self.mirrors.seen == Some(self.generation) {
                self.mirrors.seen = Some(self.generation + 1);
            }
            self.generation += 1;
        }
        wrote
    }

    /// Swing the cables that the air moves (`cables::Swing`) to where they
    /// are at `clock`, Play's seconds; `None` (while editing) they hang
    /// still. Each is turned as a mover is: four numbers' rows, none of its
    /// corners. Its shadow stays where it hangs at rest, so that no light
    /// draws its shadows again for it. Returns whether anything was written.
    /// Call after [`Scene::sync`].
    pub fn sway_cables(&mut self, clock: Option<f64>) -> bool {
        let mut wrote = false;
        for (hung, it) in self.strung.values_mut() {
            if hung.cable.sway <= 0.0 && it.pose.is_none() {
                continue;
            }
            let swing = clock.and_then(|t| Some((crate::cables::Swing::of(hung)?, t)));
            let Some((swing, t)) = swing else {
                if it.pose.is_some() {
                    self.pools.write_pose(it, None);
                    wrote = true;
                }
                continue;
            };
            let rt = fio_geometry::placement::Runtime {
                centre: swing.home,
                axis: swing.axis,
                angle: swing.angle(t).to_degrees(),
            };
            let pose = crate::see_through::Pose::new(swing.home, &rt);
            self.pools.write_pose(it, Some(pose.rows()));
            wrote = true;
        }
        if wrote {
            // (No cable is a mirror.)
            if self.mirrors.seen == Some(self.generation) {
                self.mirrors.seen = Some(self.generation + 1);
            }
            self.generation += 1;
        }
        wrote
    }

    /// The sky the 3D view draws this frame: the map's panorama (read again
    /// only when a PlayerStart changed), or in Play its sky cycle's, faded
    /// as Python fades it. Call after [`Scene::sync_look`].
    pub fn sync_sky(&mut self, world: &World, session: Option<&fio_sim::session::PlaySession>) {
        let _stage = fio_prof::tally::within("look and sky");
        if self.sky_map.0 != Some(self.starts_version) {
            self.sky_map = (Some(self.starts_version), crate::sky::map_sky_image(world));
        }
        self.sky_time = session.map_or(0.0, |s| s.render_clock());
        // Over a picture the clouds need to know where it is sky.
        self.sky.panoramas.measure = self.look.clouds.is_some_and(|c| c.set);
        self.sky.sync(world, session, &self.sky_map.1);
    }

    /// Have the clouds' noise made, for a map with clouds that are drawn:
    /// `advanced` draws those of older maps too, which Classic leaves out.
    pub fn want_clouds(&mut self, advanced: bool) {
        let drawn = self.look.clouds.is_some_and(|c| c.set || advanced);
        self.sky.noise.want(drawn);
    }

    /// Lay out again what more than half of is retired, the 3D tables or the
    /// 2D views' pools: after every sync, which may have retired spans.
    fn tidy(&mut self) {
        let much = |(retired, len): (usize, usize)| retired > 4096 && retired * 2 > len;
        if much(self.pools.held_3d()) {
            self.compact_3d();
        }
        if much(self.pools.held_2d()) {
            self.compact_2d();
        }
    }

    /// Lay every object out again tightly in the 3D tables (drops retired
    /// spans), those hidden for a while too.
    fn compact_3d(&mut self) {
        let p = &mut self.pools;
        let corners = std::mem::take(&mut p.tris.data);
        let faces = std::mem::take(&mut p.faces.data);
        let objects = std::mem::take(&mut p.objects.data);
        let old = Tables {
            corners: &corners,
            faces: &faces,
            objects: &objects,
        };
        p.clear_3d();
        for it in self.brushes.iter_mut().flatten() {
            p.lift(old, it);
            if let Some(kept) = it.shown.as_mut() {
                p.lift(old, kept);
            }
        }
        // The brushes' rows by cell, as at first.
        let mut order: Vec<(spatial::Cell, &mut Item)> = Vec::new();
        for it in self.brushes.iter_mut().flatten() {
            let kept = it.shown.is_some();
            let whose = if kept {
                it.shown.as_deref_mut()
            } else {
                Some(it)
            };
            if let Some(it) = whose.filter(|it| it.is_solid()) {
                let mid = |k: usize| (it.lo[k] + it.hi[k]) / 2.0;
                let cell = spatial::cell_of_point(mid(0), mid(2), spatial::CELL_SIZE);
                order.push((cell, it));
            }
        }
        order.sort_by_key(|(cell, _)| *cell);
        let own = p.keep_rows(order.len());
        for (i, (_, it)) in order.into_iter().enumerate() {
            let start = own + i as u32;
            it.object = Some(Span { start, cap: 1 });
        }
        for it in self.brushes.iter_mut().flatten() {
            p.write_3d(it);
            if let Some(kept) = it.shown.as_mut() {
                p.write_3d(kept);
                p.write_row(kept, false);
                p.note_laid(kept, false);
            }
        }
        let cables = self.strung.values_mut().map(|(_, it)| it);
        for it in self.things.iter_mut().flatten().chain(cables) {
            p.lift(old, it);
            p.write_3d(it);
        }
    }

    /// The same of the 2D views' pools.
    fn compact_2d(&mut self) {
        self.pools.clear_2d();
        let items = self.brushes.iter_mut().chain(self.things.iter_mut());
        let cables = self.strung.values_mut().map(|(_, it)| it);
        for it in items.flatten().chain(cables) {
            it.spans[1..].fill(None);
            self.pools.write_2d(it);
        }
    }

    /// The drawn brushes that cast shadows (`CLASS_SHADOW_CASTER`, the
    /// filters' hidden left out), by brush slot, then the cables, by
    /// [`CABLE_CASTER`] and their node's. A caster's `Arc` is replaced only
    /// when its brush is derived again.
    pub fn shadow_casters(
        &self,
    ) -> impl Iterator<Item = (u32, &std::sync::Arc<crate::shadow_maps::Caster>)> + '_ {
        let brushes = 0..self.brushes.len() as u32;
        let cables = self.strung.keys().map(|slot| slot | CABLE_CASTER);
        let all = brushes.chain(cables);
        all.filter_map(|slot| Some((slot, self.shadow_caster(slot)?)))
    }

    /// Pictures have come since the last call: the brushes drawn with one
    /// that has holes throw its shadow from now on. (One derived later knows
    /// from the start.)
    pub fn cut_out(&mut self) {
        let Some(t) = &self.textures else { return };
        if std::mem::replace(&mut self.holes_seen, t.holes_version) == t.holes_version
            || !t.brush_holes()
        {
            return;
        }
        let tables = self.pools.tables();
        let holed = |it: &Item| {
            let whole = it.caster.as_ref().is_some_and(|c| c.picture.is_empty());
            let faces = it
                .faces
                .filter(|_| whole)
                .map_or(0..0, |f| f.start as usize..(f.start + f.cap) as usize);
            let mut faces = tables.faces[faces].iter();
            faces.any(|f| t.holes(f.texture()) == Some(true))
        };
        for (slot, it) in self.brushes.iter_mut().enumerate() {
            // (A hidden one keeps what it was while it showed.)
            let mut next = it.as_mut();
            while let Some(it) = next {
                if holed(it) && it.cut_out(it.written(tables).as_ref(), Some(t)) {
                    if let (Some(home), Some(rt), Some(c)) = (it.home, it.posed_at, &it.caster) {
                        let pose = crate::see_through::Pose::new(home, &rt);
                        it.posed_caster = Some(std::sync::Arc::new(c.posed(&pose)));
                    }
                    self.caster_changes.note(slot as u32);
                }
                next = it.shown.as_deref_mut();
            }
        }
        for (slot, (_, it)) in &mut self.strung {
            if holed(it) && it.cut_out(it.written(tables).as_ref(), Some(t)) {
                self.caster_changes.note(slot | CABLE_CASTER);
            }
        }
        self.caster_changes.trim(0);
    }

    /// The one of the brush in `slot`, or of a cable ([`CABLE_CASTER`]), if
    /// it casts.
    pub fn shadow_caster(&self, slot: u32) -> Option<&std::sync::Arc<crate::shadow_maps::Caster>> {
        let it = match slot & CABLE_CASTER {
            0 => self.brushes.get(slot as usize)?.as_ref()?,
            _ => &self.strung.get(&(slot & !CABLE_CASTER))?.1,
        };
        let c = it.posed_caster.as_ref().or(it.caster.as_ref())?;
        Pools::on_3d(it).then_some(c)
    }

    /// [`Scene::shadow_casters`] that Play never moves (`_env_split_casters`'
    /// static: not a mover, door or brush body), as authored.
    pub fn standing_shadow_casters(
        &self,
    ) -> impl Iterator<Item = &std::sync::Arc<crate::shadow_maps::Caster>> + '_ {
        (0..self.brushes.len() as u32).filter_map(|slot| self.standing_caster(slot))
    }

    /// The console's `radiosity`: whether Advanced's sky light goes on from
    /// the surfaces it meets (`crate::radiosity`).
    pub fn radiosity(&self) -> bool {
        self.radiosity
    }

    /// Set it: from off, every brush there has its sides' colours worked
    /// out, and to off, dropped. While it is on a brush made or changed
    /// brings its own.
    pub fn set_radiosity(&mut self, on: bool) {
        if std::mem::replace(&mut self.radiosity, on) == on {
            return;
        }
        let tables = self.pools.tables();
        for it in self.brushes.iter_mut().flatten() {
            // (A hidden one keeps what it was while it showed.)
            let mut next = Some(it);
            while let Some(it) = next {
                if on {
                    it.wear_skin(it.written(tables).as_ref());
                } else {
                    it.skin = None;
                }
                next = it.shown.as_deref_mut();
            }
        }
    }

    /// The map's own `radiosity`, its primary PlayerStart's
    /// ([`fio_sim::hd_sky::map_radiosity`]). Read again only when a
    /// PlayerStart changed, and taken only when it is another than it was, so
    /// the console's stands until then; what the user set by hand wins over
    /// it. Call after [`Scene::sync`].
    pub fn sync_radiosity(&mut self, world: &World) {
        let (seen, was) = self.map_radiosity;
        if seen == Some(self.starts_version) {
            return;
        }
        let on = fio_sim::hd_sky::map_radiosity(world);
        self.map_radiosity = (Some(self.starts_version), on);
        if on != was && !self.radiosity_by_hand() {
            self.set_radiosity(on);
        }
    }

    /// Whether the user set it on Settings > Advanced.
    pub fn radiosity_by_hand(&self) -> bool {
        use crate::graphics::{Knob, FOLLOWS};
        self.graphics.get(Knob::Radiosity) != FOLLOWS
    }

    /// What it is, or would be, without the user's own setting.
    pub fn radiosity_followed(&self) -> bool {
        match self.radiosity_by_hand() {
            true => self.map_radiosity.1,
            false => self.radiosity,
        }
    }

    /// The colours of [`Scene::standing_shadow_casters`], one for each.
    pub fn standing_skins(
        &self,
    ) -> impl Iterator<Item = Option<&std::sync::Arc<crate::radiosity::Skin>>> + '_ {
        (0..self.brushes.len() as u32)
            .filter_map(|slot| self.standing(slot))
            .map(|it| it.skin.as_ref())
    }

    fn standing_caster(&self, slot: u32) -> Option<&std::sync::Arc<crate::shadow_maps::Caster>> {
        self.standing(slot)?.caster.as_ref()
    }

    /// The brush at `slot`, if it casts and Play never moves it.
    fn standing(&self, slot: u32) -> Option<&Item> {
        let it = self.brushes.get(slot as usize)?.as_ref()?;
        let gone = it.filtered || it.parked || it.home.is_some();
        (!gone && it.caster.is_some()).then_some(it)
    }

    /// [`Pools::stats`], then what the objects themselves keep to write the
    /// pools from: (table, elements, bytes, retired elements).
    pub fn stats(&self) -> Vec<(String, usize, usize, usize)> {
        let mut out = self.pools.stats();
        let vec = |v: usize, size: usize| v * size;
        for (name, table) in [("brush", &self.brushes), ("thing", &self.things)] {
            let items = || table.iter().flatten();
            let mut row = |what: &str, n: usize, bytes: usize| {
                out.push((format!("{name}.{what}"), n, bytes, 0));
            };
            let kept = || items().filter_map(|i| i.shown.as_deref());
            let bytes = |i: &Item| {
                std::mem::size_of::<Item>()
                    + i.fill
                        .iter()
                        .map(|f| f.capacity() * std::mem::size_of::<Fill>())
                        .sum::<usize>()
                    + i.segs
                        .iter()
                        .map(|f| f.capacity() * std::mem::size_of::<Seg>())
                        .sum::<usize>()
                    + i.caster.as_ref().map_or(0, |c| caster_bytes(c))
            };
            row("kept while hidden", kept().count(), kept().map(bytes).sum());
            row(
                "items",
                items().count(),
                vec(table.capacity(), std::mem::size_of::<Option<Item>>()),
            );
            let n = items().flat_map(|i| &i.fill).map(Vec::capacity).sum();
            row("fills", n, vec(n, std::mem::size_of::<Fill>()));
            let n = items().flat_map(|i| &i.segs).map(Vec::capacity).sum();
            row("segments", n, vec(n, std::mem::size_of::<(Seg, Role)>()));
            let casters = || items().flat_map(|i| [&i.caster, &i.posed_caster]).flatten();
            let n = casters().map(|c| c.tris.capacity()).sum();
            let own = casters().count() * std::mem::size_of::<crate::shadow_maps::Caster>();
            let held = casters().map(|c| caster_bytes(c)).sum::<usize>();
            row("casters", n, held + own);
        }
        out
    }

    /// The drawn 3D triangles (degenerate ones dropped), as the shader has
    /// them, for layout-independent comparison in tests.
    pub fn triangles(&self) -> Vec<[Vertex; 3]> {
        let t = self.pools.tables();
        let corner = |at| t.corner(at);
        (0..t.corners.len())
            .step_by(3)
            .filter_map(|at| Some([corner(at)?, corner(at + 1)?, corner(at + 2)?]))
            .filter(|t| live(t))
            .collect()
    }

    /// How many [`Scene::triangles`] there are.
    pub fn triangle_count(&self) -> usize {
        let t = self.pools.tables();
        let whole = |at: usize| live(&t.corners[at..at + 3]);
        (0..t.corners.len())
            .step_by(3)
            .filter(|&at| t.shown(at) && whole(at))
            .count()
    }

    /// The drawn brushes' 2D descriptions (the filters' hidden left out),
    /// gathered again only after the scene changed: a view places them
    /// each frame, it does not derive them.
    pub fn labels_2d(&mut self) -> (&[Label2D], &[Tag2D]) {
        if self.labels_seen != Some(self.filtered_version) {
            self.labels_seen = Some(self.filtered_version);
            let was = (
                std::mem::take(&mut self.labels),
                std::mem::take(&mut self.tags),
            );
            fn held<'a>(
                table: &'a [Option<Item>],
                slots: &'a mut std::collections::BTreeSet<u32>,
                has: fn(&Item) -> bool,
            ) -> impl Iterator<Item = &'a Item> {
                let of = |s: u32| table.get(s as usize).and_then(Option::as_ref);
                slots.retain(|&s| of(s).is_some_and(has));
                slots
                    .iter()
                    .filter_map(move |&s| of(s))
                    .filter(|it| !it.filtered)
            }
            self.labels = held(&self.brushes, &mut self.label_slots, |it| {
                it.label.is_some()
            })
            .filter_map(|it| it.label.as_deref().cloned())
            .collect();
            let [brushes, things] = &mut self.tag_slots;
            let tag = |it: &Item, thing| {
                it.tag.map(|colour| Tag2D {
                    lo: it.lo,
                    hi: it.hi,
                    colour,
                    thing,
                })
            };
            self.tags = held(&self.brushes, brushes, |it| it.tag.is_some())
                .filter_map(|it| tag(it, false))
                .chain(
                    held(&self.things, things, |it| it.tag.is_some())
                        .filter_map(|it| tag(it, true)),
                )
                .collect();
            let other = was.0 != self.labels || was.1 != self.tags;
            self.labels_version += u64::from(other);
        }
        (&self.labels, &self.tags)
    }

    /// One 2D view's live fill triangles and segments, overlay included
    /// (nulls dropped).
    pub fn view_2d(&self, v: usize) -> (Vec<[Fill; 3]>, Vec<Seg>) {
        let p = &self.pools;
        let segs = p.segs[v]
            .data
            .iter()
            .chain(&p.overlay[v].data)
            .filter(|s| s[8] != 0.0)
            .copied()
            .collect();
        (live_triangles(&self.pools.fills[v].data), segs)
    }
}

/// Whether `t` is a triangle, not the filler a retired span holds.
fn live<T: PartialEq>(t: &[T]) -> bool {
    !(t[0] == t[1] && t[1] == t[2])
}

fn live_triangles<T: Copy + PartialEq>(data: &[T]) -> Vec<[T; 3]> {
    data.chunks_exact(3)
        .filter(|t| live(t))
        .map(|t| [t[0], t[1], t[2]])
        .collect()
}

fn rgba(c: [u8; 4]) -> [f32; 4] {
    c.map(|x| x as f32 / 255.0)
}

fn flag(rec: &Map, k: &str) -> bool {
    rec.get(k).is_some_and(Value::truthy)
}

/// The Python 2D view's pen and fill for a brush (`_BRUSH_STYLE_COLOURS`
/// and the precedence in `View2D.draw_brushes`; the flash of a paste is drawn over it,
/// `view2d_tools::flash_2d`).
pub fn brush_style_2d(rec: &Map) -> ([f32; 4], [f32; 4]) {
    let look = |pen: [u8; 4], fill: [u8; 4]| (rgba(pen), rgba(fill));
    if flag(rec, "lock") {
        look([255, 105, 97, 255], [74, 4, 4, 20])
    } else if flag(rec, "is_gravity_volume") {
        look([170, 110, 255, 190], [150, 80, 255, 34])
    } else if flag(rec, "is_section") {
        look([255, 120, 190, 190], [255, 120, 190, 14])
    } else if flag(rec, "is_trigger") {
        look([0, 255, 255, 150], [0, 255, 255, 30])
    } else if let Some(tool) = faces::solid_tool_kind(rec) {
        if tool == "clip" {
            look([230, 60, 60, 200], [204, 32, 32, 70])
        } else {
            look([215, 200, 70, 200], [190, 175, 40, 40])
        }
    } else if rec.get("operation").and_then(Value::as_str) == Some("subtract") {
        look([255, 0, 0, 255], [255, 0, 0, 30])
    } else if flag(rec, "is_fog") {
        let c = match rec.get("fog_color") {
            Some(Value::Array(a)) if a.len() >= 3 => {
                [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(0.5) as f32)
            }
            _ => [0.5, 0.6, 0.7],
        };
        ([c[0], c[1], c[2], 1.0], [c[0], c[1], c[2], 0.3])
    } else if flag(rec, "is_mover") {
        look([0, 120, 255, 255], [0, 120, 255, 50])
    } else if flag(rec, "is_door") {
        look([228, 196, 164, 255], [240, 128, 0, 22])
    } else if flag(rec, "is_physics") {
        look([60, 220, 90, 255], [40, 200, 70, 45])
    } else {
        look([211, 211, 211, 255], [200, 200, 200, 30])
    }
}

/// A light row of the renderer's light list: `[source xyz, intensity]`,
/// `[colour rgb, radius]`, `[box centre xyz, turn]`, `[box half xyz,
/// falloff]` (falloff 0: a point light; 1 round, 2 flat: a light volume).
/// `turn`: a volume's box at an angle ([`crate::lightgrid::turn_of`]), 0 for
/// one along the world's axes; a lamp's cookie, spotlight or caustics.
pub type LightRow = [f32; 16];

/// The cell the brush in `row` stands in.
fn cell_of(world: &World, row: usize) -> spatial::Cell {
    let p = world.brushes.pos[row];
    spatial::cell_of_point(p.x, p.z, spatial::CELL_SIZE)
}

/// The flags the brush in `row` is drawn by: while editing, its own; hidden
/// when it is live for the others of a match alone.
fn drawn_flags(
    world: &World,
    row: usize,
    editing: bool,
    bubble: &fio_sim::streaming::bubble::Bubble,
) -> u16 {
    let mut flags = world.brushes.flags[row];
    if bubble.brush_is_out(world.brushes.handle(row).slot) {
        flags |= bf::HIDDEN;
    }
    if !editing || !world.brushes.is_parked(row) {
        return flags;
    }
    let own = if flags & bf::HIDDEN_ITSELF != 0 {
        bf::HIDDEN
    } else {
        0
    };
    flags & !(bf::PARKED | bf::SECTION_OFF | bf::HIDDEN) | own
}

/// An entity that lights and is hidden: out of the running world, so it
/// gives no light in Play (`_get_active_lights`).
fn hidden_light(world: &World, row: usize) -> bool {
    matches!(&*world.things.kind[row], "light" | "lightvolume" | "decal")
        && world.things.hidden(row)
}

/// A Light's or LightVolume's light row, as `EntityTable` fills its light
/// columns: a Light by `_light_color_of` / `_light_float` / `_light_bool`
/// (colour 0-255 clamped, intensity 1 and radius 512 by default); a
/// LightVolume by `light_volumes.volume_light` (source at `pos +
/// source_offset`, box `volume_size` (each at least 8, 256 by default),
/// radius its reach: source to farthest corner, + 1; Rust only: its box is
/// turned about the vertical by the yaw of its `rotation`, `[0, yaw, 0]`, as
/// a Prop is, and `source_offset` stays along the world's axes). None when
/// off (`state`) or neither. In the editor a hidden light still lights, as in
/// Python. (An emissive decal's is `PlacedDecals::light_of`, an Effect's
/// `effects`.)
fn light_of(world: &World, row: usize) -> Option<LightRow> {
    let kind = &*world.things.kind[row];
    let volume = match kind {
        "light" => false,
        "lightvolume" => true,
        _ => return None,
    };
    let props = &world.things.props[row];
    let num = |k: &str, d: f64| match props.get(k) {
        None => d,
        Some(Value::Str(s)) => s.trim().parse().unwrap_or(d),
        Some(v) => v.as_f64().unwrap_or(d),
    };
    let on = match props.get("state") {
        None => true,
        Some(Value::Str(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
    };
    if !on {
        return None;
    }
    let colour = match props
        .get("colour")
        .filter(|v| v.truthy())
        .and_then(Value::as_array)
    {
        Some(a) if a.len() >= 3 => {
            [0, 1, 2].map(|i| (a[i].as_f64().unwrap_or(255.0) / 255.0).clamp(0.0, 1.0))
        }
        _ => [1.0; 3],
    };
    let vec3 = |k: &str, d: [f64; 3]| match props.get(k).and_then(Value::as_array) {
        Some(a) if a.len() == 3 => {
            let v: Vec<f64> = a
                .iter()
                .filter_map(Value::as_f64)
                .filter(|x| x.is_finite())
                .collect();
            if v.len() == 3 {
                [v[0], v[1], v[2]]
            } else {
                d
            }
        }
        _ => d,
    };
    let p = world.things.pos[row];
    let pos = [p.x, p.y, p.z];
    let intensity = num("intensity", 1.0);
    let mut turn = 0.0;
    let (source, radius, half, falloff) = if volume {
        let size = vec3("volume_size", [256.0; 3]).map(|v| v.abs().max(8.0));
        let mut half = size.map(|v| v / 2.0);
        let off = vec3("source_offset", [0.0; 3]);
        let mut to = off;
        let yaw = vec3("rotation", [0.0; 3])[1] % 360.0;
        if yaw != 0.0 {
            // Its box at an angle: whole quarters change its sides over, and
            // what is left turns it. (Its source stands where it is.)
            let quarters = (yaw / 90.0).round();
            if quarters % 2.0 != 0.0 {
                half.swap(0, 2);
            }
            let left = (yaw - quarters * 90.0).to_radians();
            let (s, c) = left.sin_cos();
            to = [off[0] * c - off[2] * s, off[1], off[0] * s + off[2] * c];
            turn = (left / 2.0).tan();
        }
        let far: f64 = (0..3).map(|k| (half[k] + to[k].abs()).powi(2)).sum();
        let falloff = match props
            .get("falloff")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_lowercase())
        {
            Some(s) if s == "flat" => 2.0,
            _ => 1.0,
        };
        (
            [0, 1, 2].map(|k| pos[k] + off[k]),
            far.sqrt() + 1.0,
            half,
            falloff,
        )
    } else {
        (pos, num("radius", 512.0), [0.0; 3], 0.0)
    };
    // volume_light: a non-finite intensity is 1, a negative one 0.
    let intensity = match (volume, intensity.is_finite()) {
        (true, false) => 1.0,
        (true, true) => intensity.max(0.0),
        _ => intensity,
    };
    let f = |x: f64| x as f32;
    Some([
        f(source[0]),
        f(source[1]),
        f(source[2]),
        f(intensity),
        f(colour[0]),
        f(colour[1]),
        f(colour[2]),
        f(radius),
        f(pos[0]),
        f(pos[1]),
        f(pos[2]),
        f(turn),
        f(half[0]),
        f(half[1]),
        f(half[2]),
        falloff,
    ])
}

/// `light_cookies.cookie_of` and `cookie_shadow_floor`: a Light's cookie
/// image (normalised) and how bright its image stays in its own shadow,
/// when `cookie_enabled` is explicitly true and `cookie_texture` names one.
pub fn cookie_of(props: &fio_json::Map) -> Option<(String, f32)> {
    let enabled = match props.get("cookie_enabled")? {
        Value::Str(s) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        v => v.truthy(),
    };
    let path = props
        .get("cookie_texture")
        .and_then(Value::as_str)?
        .trim()
        .replace('\\', "/");
    if !enabled || path.is_empty() {
        return None;
    }
    let floor = match props.get("cookie_shadow_floor") {
        None => COOKIE_SHADOW_FLOOR,
        Some(Value::Str(s)) => s.trim().parse().unwrap_or(COOKIE_SHADOW_FLOOR),
        Some(v) => v.as_f64().unwrap_or(COOKIE_SHADOW_FLOOR),
    };
    let floor = if floor.is_nan() {
        COOKIE_SHADOW_FLOOR
    } else {
        floor.clamp(0.0, 1.0)
    };
    Some((path, floor as f32))
}

/// `shaders.COOKIE_SHADOW_FLOOR`.
pub const COOKIE_SHADOW_FLOOR: f64 = 0.15;

/// A light row's cookie float: the image's id (its layer + 1) plus half
/// its shadow floor; 0 for none (`cookie_tint` in gfx.rs unpacks it).
pub fn cookie_code(id: usize, floor: f32) -> f32 {
    id as f32 + floor.clamp(0.0, 1.0) * 0.5
}

/// A Light's Spotlight (`spot_enabled`): the way it shines, by `spot_yaw` and
/// `spot_pitch` (degrees, as a decal's), and the cosine of its cone's edge
/// (half of `spot_angle`) packed between 0 and 1, where neither no cookie (0)
/// nor one (1 and up) nor a caustic (below 0) is (`spot_lit` in gfx.rs).
pub fn spot_of(props: &fio_json::Map) -> Option<([f32; 3], f32)> {
    if !props.get("spot_enabled").is_some_and(Value::truthy) {
        return None;
    }
    let num = |k: &str, d: f64| {
        let v = props.get(k).and_then(Value::as_f64);
        v.filter(|v| v.is_finite()).unwrap_or(d)
    };
    let (yaw, pitch) = (num("spot_yaw", 0.0), num("spot_pitch", -90.0));
    let ((ys, yc), (ps, pc)) = (yaw.to_radians().sin_cos(), pitch.to_radians().sin_cos());
    let edge = (num("spot_angle", 45.0).clamp(2.0, 170.0) / 2.0)
        .to_radians()
        .cos();
    let way = [pc * yc, ps, -pc * ys].map(|v| v as f32);
    Some((way, ((edge + 2.0) / 4.0) as f32))
}

/// Whether the view filters in `mask` leave `it` out: its group, or (a
/// brush of nothing but nodraw faces) Filter > Nodraw.
/// `ViewFilters.hides_brush` / `hides_thing`: its filter group, its
/// sections switched off, a hidden visgroup holding it, or outside the cordon (a brush reaching into the
/// box shows; an entity must stand in it).
fn hidden_by(
    mask: u32,
    ids: &std::collections::HashSet<String>,
    cordon: Option<([f64; 3], [f64; 3])>,
    it: &Item,
) -> bool {
    use crate::filters::{group, hides};
    it.off
        || hides(mask, it.group)
        || (it.all_nodraw && hides(mask, group::NODRAW))
        || (!ids.is_empty() && !it.id.is_empty() && ids.contains(&*it.id))
        || cordon.is_some_and(|(lo, hi)| !(0..3).all(|i| it.hi[i] >= lo[i] && it.lo[i] <= hi[i]))
}

fn empty_item() -> Item {
    Item {
        gen: 0,
        selected: false,
        group: 0,
        filtered: false,
        off: false,
        parked: false,
        all_nodraw: false,
        flat: false,
        mirror: None,
        id: Box::from(""),
        lo: [0.0; 3],
        hi: [0.0; 3],
        mesh: Some(Mesh::default()),
        colour: [0.0; 3],
        fill: Default::default(),
        segs: Default::default(),
        label: None,
        tag: None,
        home: None,
        faces: None,
        object: None,
        pose: None,
        spans: [None; SPANS],
        corners: 0,
        laid: None,
        brush: false,
        caster: None,
        skin: None,
        posed_caster: None,
        posed_at: None,
        made_of: None,
        shown: None,
        left: None,
    }
}

/// The solved shape of a brush whose 3D part can wait until it is switched
/// on, and into `bounds` the box that part would have given it. `None`: a
/// curve, or one with a face that is not simply drawn (a tool's texture says
/// how the 2D views show it, and which corners count).
fn flat_shape(
    rec: &Map,
    bounds: &mut ([f64; 3], [f64; 3]),
) -> Option<std::sync::Arc<fio_geometry::convex::ConvexGeometry>> {
    use fio_geometry::faces;
    let tool = |n: &String| faces::is_tool_texture(n) || faces::texture_stem(n) == "caulk";
    if brush::is_curve(rec) || faces::face_textures(rec).iter().any(tool) {
        return None;
    }
    let shape = brush::get_shape(rec, &brush::Solve).filter(|s| s.is_valid())?;
    for face in shape.faces().filter(|f| f.indices.len() >= 3) {
        for &i in face.indices {
            let v = shape.mesh.verts[i as usize];
            for (a, v) in [v.x, v.y, v.z].into_iter().enumerate() {
                // (The vertices drawn are of single precision.)
                bounds.0[a] = bounds.0[a].min(f64::from(v as f32));
                bounds.1[a] = bounds.1[a].max(f64::from(v as f32));
            }
        }
    }
    Some(shape)
}

fn derive_brush(
    rec: &Map,
    flags: u16,
    bounds: &mut ([f64; 3], [f64; 3]),
    tex: Option<crate::mapview::TextureOf>,
    // Its slot, and what it has in common with its neighbours.
    (slot, seam, smooth): (
        u32,
        Option<&fio_geometry::patch_mesh::Seam>,
        &crate::smooth_brushes::Smooth,
    ),
    solid: bool,
    parked: bool,
) -> Item {
    let mut it = empty_item();
    it.brush = true;
    let shown = crate::mapview::brush_drawn(rec, flags);
    let flat = (parked && shown && !solid)
        .then(|| flat_shape(rec, bounds))
        .flatten();
    it.flat = flat.is_some();
    let shown = shown && !it.flat;
    let curve = if shown {
        crate::curve_mesh::mesh(rec, seam)
    } else {
        None
    };
    if shown {
        it.caster = crate::shadow_maps::caster_of(rec, flags, curve.as_ref());
    }
    let (mut local, mut idx) = (Vec::new(), Vec::new());
    let drawn = match &curve {
        _ if !shown && !solid => false,
        Some(m) => {
            crate::curve_mesh::emit(rec, m, &mut local, &mut idx, if solid { None } else { tex })
        }
        None if solid => crate::mapview::solid_mesh(rec, flags, &mut local, &mut idx),
        None => brush_mesh(rec, flags, &mut local, &mut idx, tex),
    };
    if drawn {
        smooth.light(slot, &mut local);
        it.mesh = Some(Mesh::new(&local, &idx));
        let bits = |v: &Vertex, b: f32| v[crate::mapview::V_BITS] == b;
        it.mirror = local
            .iter()
            .any(|v| bits(v, crate::mapview::FACE_MIRROR))
            .then(|| crate::mirror_views::fade_of(rec));
        it.all_nodraw = local.iter().all(|v| bits(v, crate::mapview::FACE_NODRAW));
        for v in &local {
            for a in 0..3 {
                bounds.0[a] = bounds.0[a].min(v[a] as f64);
                bounds.1[a] = bounds.1[a].max(v[a] as f64);
            }
        }
    }
    // 2D: the convex silhouette (a box brush's is its rectangle), filled
    // and outlined, as View2D.draw_brushes, or a curve's wire; hidden and
    // degenerate brushes draw nothing here.
    if flags & bf::HIDDEN != 0 {
        return it;
    }
    it.tag = tag_of(rec, crate::hierarchy_menu::TAG_KEY);
    let (pen, fill) = brush_style_2d(rec);
    if brush::is_curve(rec) {
        if let Some(w) = fio_geometry::patch_mesh::wire_grid(rec) {
            for (v, kind) in ViewKind::ALL.into_iter().enumerate() {
                let (a1, a2) = kind.axes();
                crate::curve_mesh::wire(&w, a1, a2, |a, b| {
                    let seg = [a[0], a[1], b[0], b[1], pen[0], pen[1], pen[2], pen[3], 1.0];
                    it.segs[v].push((seg, Role::Outline));
                });
            }
        }
        return it;
    }
    // A trigger's, fog's, section's or gravity volume's pen is dashed while unselected
    // (a negative width; the selected pen is solid); a mover door is filled
    // half mover blue, half door orange.
    let width = if crate::type_labels::dashed(rec) {
        -1.0
    } else {
        1.0
    };
    let mover_door = crate::type_labels::is_mover_door(rec);
    let text = crate::type_labels::label_text(rec);
    let moving = flag(rec, "is_mover") || flag(rec, "is_door");
    let mut label = text.map(|text| {
        Box::new(Label2D {
            text: text.into(),
            hulls: Default::default(),
            motion: [None; VIEWS],
            directions: crate::type_labels::direction_marks(rec),
        })
    });
    let shape = if brush::brush_has_geometry(rec) {
        flat.or_else(|| brush::get_shape(rec, &brush::Solve).filter(|s| s.is_valid()))
    } else {
        None
    };
    let size = match rec.get("size") {
        Some(Value::Array(a)) if a.len() >= 3 => [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(0.0)),
        _ => [0.0; 3],
    };
    let (lo, hi) = fio_editor::pick::brush_bounds(rec);
    for (v, kind) in ViewKind::ALL.into_iter().enumerate() {
        let (a1, a2) = kind.axes();
        if size[a1] <= 0.0 || size[a2] <= 0.0 {
            continue;
        }
        let hull: Vec<(f64, f64)> = match &shape {
            Some(s) => s.silhouette(a1, a2),
            None => vec![
                (lo[a1], lo[a2]),
                (hi[a1], lo[a2]),
                (hi[a1], hi[a2]),
                (lo[a1], hi[a2]),
            ],
        };
        if hull.len() < 3 {
            continue;
        }
        let p = |(x, y): (f64, f64)| [x as f32, y as f32];
        let fan = |out: &mut Vec<Fill>, poly: &[[f32; 2]], c: [f32; 4]| {
            let f = |q: [f32; 2]| [q[0], q[1], c[0], c[1], c[2], c[3]];
            for t in 1..poly.len().saturating_sub(1) {
                out.extend([f(poly[0]), f(poly[t]), f(poly[t + 1])]);
            }
        };
        if mover_door {
            // Cut in screen orientation (the views flip y), back to world.
            let sy = crate::type_labels::screen_sign(kind);
            let screen: Vec<[f64; 2]> = hull.iter().map(|&(x, y)| [x, y * sy]).collect();
            let (blue, orange) = crate::type_labels::mover_door_halves(&screen);
            let back = |h: Vec<[f64; 2]>| {
                h.into_iter()
                    .map(|q| [q[0] as f32, (q[1] * sy) as f32])
                    .collect::<Vec<_>>()
            };
            fan(
                &mut it.fill[v],
                &back(blue),
                rgba(crate::type_labels::MOVER_DOOR_BLUE),
            );
            fan(
                &mut it.fill[v],
                &back(orange),
                rgba(crate::type_labels::MOVER_DOOR_ORANGE),
            );
        } else {
            let poly: Vec<[f32; 2]> = hull.iter().map(|&q| p(q)).collect();
            fan(&mut it.fill[v], &poly, fill);
        }
        for j in 0..hull.len() {
            let (a, b) = (p(hull[j]), p(hull[(j + 1) % hull.len()]));
            it.segs[v].push((
                [
                    a[0], a[1], b[0], b[1], pen[0], pen[1], pen[2], pen[3], width,
                ],
                Role::Outline,
            ));
        }
        if let Some(l) = label.as_mut() {
            l.hulls[v] = hull.iter().map(|&q| p(q)).collect();
            if moving {
                l.motion[v] = crate::type_labels::motion_on_screen(rec, kind).map(|d| d as f32);
            }
        }
    }
    it.label = label;
    it
}

fn derive_thing(kind: &str, p: [f64; 3], marker_box: bool, editor_only: bool) -> Item {
    let mut it = empty_item();
    let (mut local, mut idx) = (Vec::new(), Vec::new());
    let c = thing_colour(kind);
    if marker_box {
        push_box(&mut local, &mut idx, p, thing_half(kind), c);
        if editor_only {
            for v in &mut local {
                v[crate::mapview::V_BITS] = crate::mapview::FACE_EDITOR_MARKER;
            }
        }
    }
    it.mesh = Some(Mesh::new(&local, &idx));
    // (The 2D views' icon, wireframe and name: `view_marks`.)
    it
}

/// Marker half extents for an entity in the 3D view (the monster hull; a
/// small cube otherwise, starts included, so a camera at a start's eye is
/// outside its marker).
pub fn thing_half(kind: &str) -> [f64; 3] {
    match kind {
        "monster" => [25.0, 50.0, 25.0],
        _ => [8.0, 8.0, 8.0],
    }
}

/// A stable, light colour per entity type.
pub fn thing_colour(kind: &str) -> [f32; 3] {
    match kind {
        "playerstart" => [0.2, 0.9, 0.3],
        // Python's cubes (`draw_path_node_cubes`).
        "pathnode" => [1.0, 0.5, 0.0],
        "monster" => [0.9, 0.25, 0.25],
        "light" | "dlight" | "spotlight" => [1.0, 0.95, 0.5],
        _ => {
            let mut h: u32 = 2166136261;
            for b in kind.bytes() {
                h = (h ^ b as u32).wrapping_mul(16777619);
            }
            let f = |s: u32| 0.45 + ((h >> s) & 0xff) as f32 / 255.0 * 0.5;
            [f(0), f(8), f(16)]
        }
    }
}

fn push_box(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    c: [f64; 3],
    h: [f64; 3],
    col: [f32; 3],
) {
    for axis in 0..3 {
        for sign in [-1.0f64, 1.0] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut n = [0.0f32; 3];
            n[axis] = sign as f32;
            let base = verts.len() as u32;
            for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let mut p = c;
                p[axis] += sign * h[axis];
                p[u] += su * h[u];
                p[v] += sv * h[v];
                verts.push([
                    p[0] as f32,
                    p[1] as f32,
                    p[2] as f32,
                    n[0],
                    n[1],
                    n[2],
                    col[0],
                    col[1],
                    col[2],
                    crate::mapview::FACE_UNLIT,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                ]);
            }
            // Counter-clockwise seen from outside, as the brushes are (back
            // faces are culled): u x v is +axis, so a -axis side turns over.
            if sign > 0.0 {
                indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            } else {
                indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{light_of, World};

    #[test]
    fn a_light_volume_is_turned_by_its_yaw() {
        let row = |more: &str| {
            let text = format!(
                r#"{{"version":5,"brushes":[],"things":[{{"type":"light_volume","pos":[10,20,30],"properties":{{"volume_size":[600,200,80],"source_offset":[0,90,30],"falloff":"flat"{more}}}}}]}}"#
            );
            let world = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
            light_of(&world, 0).unwrap()
        };
        let straight = row("");
        assert_eq!(
            straight[8..],
            [10.0, 20.0, 30.0, 0.0, 300.0, 100.0, 40.0, 2.0]
        );
        // No turn, whole turns and half turns: nothing is.
        for same in ["[0,0,0]", "[0,360,0]", "[0,-180,0]", "[0,\"x\",0]"] {
            assert_eq!(row(&format!(r#","rotation":{same}"#)), straight, "{same}");
        }
        // Across: its sides change over, exactly.
        let across = row(r#","rotation":[0,90,0]"#);
        assert_eq!(across[11..], [0.0, 40.0, 100.0, 300.0, 2.0]);
        // At an angle, whichever way it is said: the same box; its source and
        // how far that reaches stay.
        for (yaw, sides, turn) in [
            (35.0, [300.0, 40.0], 35.0f32),
            (125.0, [40.0, 300.0], 35.0),
            (-55.0, [40.0, 300.0], 35.0),
            (215.0, [300.0, 40.0], 35.0),
            (-20.0, [300.0, 40.0], -20.0),
        ] {
            let r = row(&format!(r#","rotation":[0,{yaw},0]"#));
            assert_eq!((r[12], r[14]), (sides[0], sides[1]), "{yaw}");
            let [c, s] = crate::lightgrid::turn_of(&r);
            assert!((c - turn.to_radians().cos()).abs() < 1e-6, "{yaw}");
            assert!((s - turn.to_radians().sin()).abs() < 1e-6, "{yaw}");
            assert_eq!(r[..3], straight[..3]);
        }
    }
}
