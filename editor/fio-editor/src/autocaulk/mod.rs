//! Tools > Autocaulk: nodraw on every face nobody can see from where the
//! game is played, that is, every face that looks out into the void or lies
//! against another brush.
//!
//! 1. The space between the brushes is cut into cells ([`cells`]), and the
//!    inside and the void spread through them.
//! 2. A face goes when no part of it looks at the inside.
//! 3. Then it looks for itself ([`sight`]): from places all over the inside,
//!    whether a face that went can be seen. One that can gets its texture
//!    back.
//!
//! The picture takes part in 2 ([`Picture::before`]). A face that is all over
//! what is not inside there, and has nothing of the inside before it, goes. Any
//! other is only one that may: one column can hold a room and the roof over it,
//! so the cells decide. Where the two disagree, the check decides, and looks at
//! that face from many more places ([`Goes::unsure`]).
//!
//! How it tells the inside from the void. Each rule is here because a map
//! went wrong without it, and has a map of its own in `tests/autocaulk.rs`:
//!
//! * **The inside begins with the players**: at the Player Starts, both ends
//!   of every portal and the cameras ([`Who::must`]). Anything else, a lamp
//!   or a crate, counts only where it is not out in the void: it may stand
//!   there by mistake. With nobody in the map the rooms are inside
//!   ([`rooms`]).
//! * **The void begins where a big ball gets to** that is rolled round the map
//!   ([`ball`]). It does not fit through a hole, so a room with a hole in it
//!   is still a room, and it falls into a courtyard, which is open.
//! * **The two meet where it is narrowest** ([`cells::Space::part`]). Both
//!   spread by the widest opening there is, so a gap under a ceiling, a
//!   missing brush in a corner or a hairline is where they stop, however
//!   many there are. No map has to be closed.
//! * **A flat cell is narrow** ([`cells::Space::exits`]): the slit over a
//!   wall opens wide to the room and wide to the void, and is still a slit.
//! * **Wherever a player can stand is inside** ([`stand`]), also behind a
//!   door that is narrower than a hole in the wall.
//! * **Only what is always there and hides what is behind it is a wall**
//!   ([`Role`]): not clip, glass, water, fog, a picture with holes, a door, a
//!   mover, or what a wire can hide. They are not the hull of the map.
//! * **All of a column is inside when any of it is** ([`picture`]): rooms
//!   under rooms and roofs over them do not hide each other.
//! * **What is seen through a gap stays**: the check looks through each.
//! * **Under the open sky** a face goes only when all of the inside
//!   is behind it.
//!
//! Where it is not sure, a face stays.
//!
//! Nodraw does not touch the light: a brush throws the shadow of its whole
//! solid, whatever its faces have (`fio_app::shadow_maps::Caster`).

pub mod ball;
pub mod clip;
pub mod cells;
pub mod picture;
pub mod sight;
mod stare;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use fio_geometry::brush::{self, Solve};
use fio_geometry::convex::ConvexGeometry;
use fio_geometry::faces::{self, MaterialEdit};
use fio_geometry::{kinds, py, tool_textures};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::store::brush_flags as bf;
use fio_world::Kind;

use crate::editor::Editor;
use crate::face_texture::settle_clip;
use cells::{Body, Leaf, Link, Plane, Space, Whose};
use ball::Ball;
use picture::{Before, Picture, Span};
use sight::{Look, Shape, Sight};
use stare::{Dice, Room};

/// By an opening narrower than this the void is not said to come in: a gap
/// between two brushes of a careless builder.
pub const GAP: f64 = 2.0;
/// A room nobody is in, in a map with nobody in it, is a room if a player
/// can stand in it.
const ROOM: [f64; 3] = [50.0, 100.0, 50.0];
/// A player's eyes over the floor.
const EYES: f64 = 84.0;

/// Where the void comes in to the players.
#[derive(Clone, Debug, PartialEq)]
pub struct Leak {
    /// How wide the widest way is.
    pub width: f64,
    /// Not a hole: there is no ceiling, or no wall.
    pub open: bool,
    /// The gaps, near ones as one, the widest first.
    pub holes: Vec<DVec3>,
}

/// What Autocaulk did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Only the selected brushes were changed.
    pub selection: bool,
    /// Faces that got nodraw and have it still: towards the void, and
    /// against other brushes (or in a space nobody can get to).
    pub void: usize,
    pub covered: usize,
    /// Faces that got it, were seen, and have their texture again.
    pub put_back: usize,
    /// Faces the picture settled alone, those the cells did, and those the two
    /// disagreed about; and how many of these stayed hidden.
    pub by_picture: usize,
    pub by_cells: usize,
    pub unsure: usize,
    pub unsure_gone: usize,
    /// Faces that had nodraw or caulk before.
    pub already: usize,
    /// Triangles drawn of the map's brushes, before and after.
    pub triangles: (usize, usize),
    /// The check: from how many places, by how many looks.
    pub places: usize,
    pub looks: usize,
    /// Faces with nodraw that can still be seen, and where one is.
    pub seen: usize,
    pub seen_at: Option<(DVec3, String)>,
    /// Faces of the inside that had nodraw or caulk before and get a texture
    /// again ([`Editor::caulk_job_with`]).
    pub given_back: usize,
    /// Of those that had nodraw or caulk before, that can be seen and were
    /// left as they are.
    pub bare: usize,
    pub bare_at: Option<(DVec3, String)>,
    /// The map is not closed. (Nothing to be mended for Autocaulk.)
    pub leak: Option<Leak>,
    /// There is nobody in the map and no room: only covered faces went.
    pub no_room: bool,
}

/// 1234567 as 1,234,567.
pub fn number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", number(n), if n == 1 { one } else { many })
}

fn place(p: DVec3) -> String {
    format!("({:.0}, {:.0}, {:.0})", p.x, p.y, p.z)
}

impl Report {
    pub fn applied(&self) -> usize {
        self.void + self.covered
    }

    /// What the editor says.
    pub fn text(&self) -> String {
        let mut out = match self.applied() {
            0 => "Autocaulk: no more faces to hide".to_string(),
            n => format!(
                "Autocaulk: {} no longer drawn: {} to the void, {} covered",
                count(n, "face", "faces"),
                number(self.void),
                number(self.covered)
            ),
        };
        if self.selection {
            out += " (selected brushes only)";
        }
        out += ".";
        if self.no_room {
            out += " There is nobody in the map and no room: faces to the void were left alone.";
        }
        if self.put_back > 0 {
            out += &format!(
                " {} could be seen and {} put back.",
                count(self.put_back, "face", "faces"),
                if self.put_back == 1 { "was" } else { "were" }
            );
        }
        if self.unsure > 0 {
            out += &format!(
                " The picture and the rooms disagreed about {}, settled by looking: {} hidden.",
                count(self.unsure, "face", "faces"),
                number(self.unsure_gone)
            );
        }
        if self.places > 0 {
            out += &format!(
                " Checked from {}: ",
                count(self.places, "place", "places")
            );
            out += &match (&self.seen_at, self.seen) {
                (Some((at, name)), n) => format!(
                    "{} can still be seen, one at {} on {name}.",
                    count(n, "nodraw face", "nodraw faces"),
                    place(*at)
                ),
                _ if self.bare > 0 => "none of them can be seen.".into(),
                _ => "no nodraw face can be seen.".into(),
            };
        }
        if self.given_back > 0 {
            out += &format!(
                " {} had nodraw or caulk before and looked at the inside: {} given a texture back.",
                count(self.given_back, "other face", "other faces"),
                if self.given_back == 1 { "it was" } else { "they were" }
            );
        }
        if let Some((at, name)) = &self.bare_at {
            out += &format!(
                " {} had nodraw or caulk before and can be seen, one at {} on {name}.",
                count(self.bare, "face", "faces"),
                place(*at)
            );
        }
        match &self.leak {
            Some(l) if l.open => {
                out += " The map is open to the sky: a face to the void went only if all of the inside is behind it."
            }
            Some(l) => {
                out += &format!(
                    " (The map is not closed: {}, up to {:.0} units wide.",
                    count(l.holes.len().max(1), "gap", "gaps"),
                    l.width.max(1.0)
                );
                out += &l.holes.first().map_or(String::new(), |h| format!(" One is at {}.", place(*h)));
                out += ")";
            }
            None => {}
        }
        out
    }
}

/// What a brush is to Autocaulk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Role {
    /// It hides what is behind it: always there, never moved, and nothing is
    /// seen through it.
    blocks: bool,
    /// Though it does, looks go through it: a GUI's picture may have holes.
    through: bool,
    /// Its faces may be given nodraw.
    ours: bool,
}

/// A brush that takes part.
struct Item {
    row: usize,
    name: String,
    /// It is one of those to change.
    chosen: bool,
    role: Role,
    geometry: bool,
    shape: Arc<ConvexGeometry>,
    faces: Vec<FaceOf>,
}

struct FaceOf {
    key: String,
    /// Its plane's place in the record; none of a plain box.
    plane: usize,
    at: Plane,
    pts: Vec<DVec3>,
    /// Nothing is drawn on it; and it is to be left as it is.
    bare: bool,
    kept: bool,
    /// It had nodraw before, and is to have a texture if it can be seen.
    old: bool,
}

impl Item {
    /// Nodraw on these faces of `rec`.
    fn give(&self, rec: &mut Map, faces: &[usize]) {
        for &f in faces {
            let edit = MaterialEdit::default().texture(tool_textures::NODRAW);
            faces::set_face_material(rec, &self.faces[f].key, &edit);
        }
        // Nothing of it is drawn: a plain nodraw brush now.
        settle_clip(rec);
    }

    /// The texture most of it has: for a face that has none.
    fn most(&self, rec: &Map) -> Option<String> {
        let mut all: BTreeMap<&str, f64> = BTreeMap::new();
        for f in &self.faces {
            let t = self.texture(rec, f);
            if !t.is_empty() && !tools_own(t) {
                *all.entry(t).or_default() += cells::area(&f.pts);
            }
        }
        // (The first of those that have as much.)
        let more = |a: Option<(String, f64)>, (t, n): (&str, f64)| match a {
            Some(a) if a.1 >= n => Some(a),
            _ => Some((t.to_string(), n)),
        };
        all.into_iter().fold(None, more).map(|m| m.0)
    }

    /// It as it is drawn, any face that is not looked through.
    fn looks(&self) -> Shape {
        let (lo, hi) = self.shape.bounds();
        let look = |f: &FaceOf| (f.at, if f.bare { Look::Bare } else { Look::Drawn });
        Shape {
            sides: self.faces.iter().map(look).collect(),
            lo,
            hi,
            stops: self.role.blocks && !self.role.through,
        }
    }

    fn texture<'a>(&self, rec: &'a Map, f: &FaceOf) -> &'a str {
        let of = |v: Option<&'a Value>| v.and_then(Value::as_str).unwrap_or("");
        if self.geometry {
            let planes = rec.get("geometry").and_then(|g| g.get("planes"));
            let planes = planes.and_then(Value::as_array);
            of(planes
                .and_then(|p| p.get(f.plane))
                .and_then(|p| p.get("texture")))
        } else {
            of(rec.get("textures").and_then(|t| t.get(&f.key)))
        }
    }
}

/// Nothing is drawn on it, in Play.
fn bare(texture: &str) -> bool {
    faces::is_tool_texture(texture) || faces::texture_stem(texture) == "caulk"
}

/// A tool's texture of any sort is left alone.
fn tools_own(texture: &str) -> bool {
    bare(texture)
        || texture
            .replace('\\', "/")
            .to_lowercase()
            .contains("tools/")
}

fn named(rec: &Map, what: &str) -> String {
    match rec.get("name").and_then(Value::as_str) {
        Some(n) if !n.is_empty() => format!("'{n}'"),
        _ => what.to_string(),
    }
}

// -- who hides what --------------------------------------------------------------

/// The ids and names wires lead to, other than by an input that only
/// changes a brush's colour or glow: what a wire can hide, show or remove.
struct Wired {
    to: HashSet<String>,
    /// The console commands of the map: a name in one may be anything.
    commands: Vec<String>,
}

impl Wired {
    fn of(ed: &Editor) -> Wired {
        let mut w = Wired {
            to: HashSet::new(),
            commands: Vec::new(),
        };
        let b = &ed.world.brushes;
        for rec in &b.records {
            for key in ["io_connections", "_io_connections"] {
                if let Some(Value::Array(io)) = rec.get(key) {
                    w.wires(io);
                }
            }
        }
        let t = &ed.world.things;
        for row in 0..t.len() {
            w.wires(&t.io[row]);
            for key in ["command", "commands"] {
                if let Some(Value::Str(s)) = t.props[row].get(key) {
                    w.commands.push(s.to_lowercase());
                }
            }
        }
        // A visgroup or a brush group that is wired is its members.
        if let Some(Value::Array(groups)) = ed.world.level_value("visgroups") {
            for g in groups {
                let text = |k: &str| g.get(k).and_then(Value::as_str).unwrap_or("");
                if w.names(text("id")) || w.names(text("name")) {
                    let ids = g.get("ids").and_then(Value::as_array);
                    let ids = ids.into_iter().flatten().filter_map(Value::as_str);
                    w.to.extend(ids.map(String::from));
                }
            }
        }
        w
    }

    fn wires(&mut self, io: &[Value]) {
        for c in io {
            let text = |k: &str| c.get(k).map(py::py_str).unwrap_or_default();
            let input = text("input").to_lowercase();
            if matches!(input.as_str(), "settint" | "cleartint") || input.contains("glow") {
                continue;
            }
            for k in ["target", "target_id"] {
                let to = text(k).trim().to_string();
                if !to.is_empty() && c.get(k).is_some_and(Value::truthy) {
                    self.to.insert(to);
                }
            }
        }
    }

    fn names(&self, s: &str) -> bool {
        let s = s.trim();
        !s.is_empty()
            && (self.to.contains(s) || {
                let low = s.to_lowercase();
                self.commands.iter().any(|c| c.contains(&low))
            })
    }

    fn leads_to(&self, rec: &Map) -> bool {
        ["id", "name", crate::editor::GROUP_KEY]
            .iter()
            .any(|k| rec.get(k).and_then(Value::as_str).is_some_and(|s| self.names(s)))
    }
}

fn role(holes: &HashSet<String>, rec: &Map, flags: u16, textures: &[&str]) -> Role {
    let no = Role::default();
    if flags & (bf::HIDDEN | bf::DISABLED | bf::TRIGGER | bf::WATER | bf::SECTION | bf::PIECE) != 0
        || rec.get("operation").and_then(Value::as_str) == Some("subtract")
        || kinds::is_water_or_fog(rec)
        || kinds::is_gravity_volume(rec)
        || faces::is_clip(rec)
        || brush::is_curve(rec)
    {
        return no;
    }
    let shader = rec.get("shader").and_then(Value::as_str).unwrap_or("");
    let glow = shader == "Glow";
    if kinds::has_behaviour(rec) || (kinds::has_shader(rec) && !glow && shader != "Default") {
        return no;
    }
    if textures.iter().any(|t| holes.contains(*t)) {
        return no;
    }
    Role {
        blocks: true,
        through: textures.iter().any(|t| faces::texture_stem(t) == "gui" && tools_own(t)),
        ours: !glow,
    }
}

impl Editor {
    /// The brushes that take part, by row.
    fn caulk_items(&self, chosen: &HashSet<usize>, give_back: bool) -> Vec<Item> {
        let b = &self.world.brushes;
        let (wired, holes) = (Wired::of(self), &self.see_through_textures);
        // What touches a section may be away with it.
        let sections: Vec<(DVec3, DVec3)> = (0..b.len())
            .filter(|&r| kinds::is_section(&b.records[r]))
            .map(|r| {
                let (p, s) = (py::pos_of(&b.records[r]), py::size_of(&b.records[r]));
                (p - s * 0.5, p + s * 0.5)
            })
            .collect();
        fio_par::map_range(b.len(), 64, |row| {
            let rec = &b.records[row];
            let shape = brush::get_shape(rec, &Solve).filter(|s| s.is_valid())?;
            let geometry = brush::brush_has_geometry(rec);
            let list: Vec<FaceOf> = shape
                .faces()
                .filter(|f| f.indices.len() >= 3)
                .map(|f| {
                    let pts: Vec<DVec3> = f
                        .indices
                        .iter()
                        .map(|&i| shape.mesh.verts[i as usize])
                        .collect();
                    let n = f.normal.normalize_or_zero();
                    let d = pts.iter().map(|p| n.dot(*p)).sum::<f64>() / pts.len() as f64;
                    FaceOf {
                        key: match geometry {
                            true => format!("#{}", f.plane),
                            false => f.tag_str().unwrap_or("").to_string(),
                        },
                        plane: f.plane,
                        at: Plane { n, d },
                        pts,
                        bare: false,
                        kept: false,
                        old: false,
                    }
                })
                .collect();
            let mut item = Item {
                row,
                name: named(rec, "a brush"),
                chosen: chosen.is_empty() || chosen.contains(&row),
                role: Role::default(),
                geometry,
                shape: shape.clone(),
                faces: list,
            };
            let textures: Vec<&str> = item.faces.iter().map(|f| item.texture(rec, f)).collect();
            let mut role = role(holes, rec, b.flags[row], &textures);
            if role.blocks {
                let (lo, hi) = shape.bounds();
                let away = |(a, z): &(DVec3, DVec3)| {
                    (0..3).all(|k| lo[k] < z[k] - 0.01 && hi[k] > a[k] + 0.01)
                };
                role.blocks = !wired.leads_to(rec) && !sections.iter().any(away);
            }
            item.role = role;
            let told: Vec<(bool, bool)> = textures.iter().map(|t| (bare(t), tools_own(t))).collect();
            for (f, t) in item.faces.iter_mut().zip(told) {
                (f.bare, f.kept) = t;
            }
            // (A brush with nothing drawn on it is meant to be so: it has no
            // texture to give.)
            if give_back && role.ours && item.chosen {
                let none = item.most(rec).is_none();
                let nodraw = |t: &str| faces::is_nodraw_texture(t) || faces::texture_stem(t) == "caulk";
                let old: Vec<bool> = item.faces.iter().map(|f| nodraw(item.texture(rec, f))).collect();
                for (f, _) in item.faces.iter_mut().zip(old).filter(|f| f.1) {
                    (f.old, f.bare, f.kept) = (true, none, none);
                }
            }
            (role.blocks || role.ours).then_some(item)
        })
        .into_iter()
        .flatten()
        .collect()
    }
}

impl Editor {
    /// Where the brushes are that players see but that are no walls.
    fn caulk_seen(&self) -> Vec<(DVec3, DVec3)> {
        let b = &self.world.brushes;
        let no = bf::HIDDEN | bf::DISABLED | bf::TRIGGER | bf::SECTION;
        let there = (0..b.len()).filter(|&r| b.flags[r] & no == 0 && !faces::is_clip(&b.records[r]));
        there
            .filter(|&r| !kinds::is_gravity_volume(&b.records[r]))
            .map(|r| {
                let (p, s) = (py::pos_of(&b.records[r]), py::size_of(&b.records[r]));
                (p - s * 0.5, p + s * 0.5)
            })
            .collect()
    }

    fn caulk_walls(&self) -> Vec<Shape> {
        let b = &self.world.brushes;
        (0..b.len())
            .filter(|&r| {
                let rec = &b.records[r];
                let there = b.flags[r] & (bf::HIDDEN | bf::DISABLED) == 0;
                there && faces::is_clip(rec) && kinds::blocks(rec, kinds::PLAYER)
            })
            .filter_map(|r| {
                let shape = brush::get_shape(&b.records[r], &Solve).filter(|s| s.is_valid())?;
                let (lo, hi) = shape.bounds();
                let side = |f: fio_geometry::convex::Face| {
                    let n = f.normal.normalize_or_zero();
                    let p = shape.mesh.verts[f.indices[0] as usize];
                    (Plane { n, d: n.dot(p) }, Look::Drawn)
                };
                Some(Shape {
                    sides: shape.faces().filter(|f| f.indices.len() >= 3).map(side).collect(),
                    lo,
                    hi,
                    stops: true,
                })
            })
            .collect()
    }
}

// -- the flood ---------------------------------------------------------------------

/// Somebody or something of the map.
#[derive(Clone, Debug)]
struct Who {
    /// It is inside, whatever is around it: a Player Start, a portal's end, a
    /// camera, a navigation node. Other things may lie about in the void.
    must: bool,
    at: DVec3,
}

/// [`Who`], in the space.
struct Seed {
    must: bool,
    /// The cells it is in, or, stood in a wall, those beside it.
    cells: Vec<u32>,
    places: Vec<DVec3>,
    /// It is out in the void.
    gone: bool,
}

/// (`opened` empty: none is.)
fn is_open(leaf: &Leaf, opened: &[bool]) -> bool {
    let looked_into = |w: &u32| opened.get(*w as usize) == Some(&true);
    !leaf.solid && leaf.windows.iter().all(looked_into)
}

impl Editor {
    fn caulk_who(&self) -> Vec<Who> {
        let t = &self.world.things;
        let must = |k: Kind| matches!(k, Kind::PlayerStart | Kind::Portal | Kind::LogicCamera);
        let mut out: Vec<Who> = (0..t.len())
            .map(|row| Who {
                must: must(t.kinds[row]),
                at: t.pos[row],
            })
            .collect();
        let meshes = self.navigation.iter().flat_map(|n| n.meshes.iter());
        out.extend(meshes.flat_map(|m| m.nodes.iter()).map(|node| Who {
            must: true,
            at: DVec3::from_array(node.pos) + DVec3::new(0.0, 8.0, 0.0),
        }));
        out
    }
}

impl Editor {
    /// Where the terrains are. (How high they are there is not known here.)
    fn caulk_ground(&self) -> Vec<[[f64; 2]; 2]> {
        let one = |v: &Value| {
            let t = v.as_object()?;
            let of = |k: &str| t.get(k).and_then(Value::as_f64);
            let size = of("chunk_size")? * of("mesh_scale").unwrap_or(1.0);
            let side = |x: &str| {
                let at = of(&format!("offset_{x}")).unwrap_or(0.0);
                let first = of(&format!("min_chunk_{x}"))?;
                Some([at + first * size, at + (of(&format!("max_chunk_{x}"))? + 1.0) * size])
            };
            let ([x0, x1], [z0, z1]) = (side("x")?, side("z")?);
            let there = t.get("enabled").and_then(Value::as_bool) != Some(false);
            (there && x1 > x0 && z1 > z0).then_some([[x0, z0], [x1, z1]])
        };
        let all = self.world.level_values();
        all.flat_map(|v| match v {
            Value::Array(list) => list.iter().collect(),
            v => vec![v],
        })
        .filter_map(one)
        .collect()
    }
}

fn seeds(who: &[Who], space: &Space, ball: &Ball) -> Vec<Seed> {
    let solid = |p: DVec3| space.leaves[space.at(p) as usize].solid;
    let seed = |w: &Who| {
        const WAYS: [f64; 3] = [4.0, 16.0, 48.0];
        let to = |k: usize, far: f64| {
            let mut q = w.at;
            q[k] += far;
            q
        };
        // (The ball is not told close to a wall: what is open to where it gets
        // is where it gets.)
        let out = |k: usize, s: f64, from: f64| {
            let clear = |far: f64| (0..=8).all(|i| !solid(to(k, s * (from + (far - from) * i as f64 / 8.0))));
            let far = |f: &&f64| **f >= from && ball.reached(to(k, s * **f));
            WAYS.iter().filter(far).any(|f| clear(*f))
        };
        let sides = || (0..3).flat_map(|k| [(k, 1.0), (k, -1.0)]);
        let mut places = Vec::new();
        if solid(w.at) {
            for (k, s) in sides() {
                let free = WAYS.iter().filter(|f| !solid(to(k, s * **f)));
                places.extend(free.map(|f| (to(k, s * f), out(k, s, *f))));
            }
        } else {
            let on_a_wall = !w.must && sides().any(|(k, s)| solid(to(k, s * 4.0)));
            let gone = ball.reached(w.at) || (on_a_wall && sides().any(|(k, s)| out(k, s, 0.0)));
            places.push((w.at, gone));
        }
        // (Behind the wall a lamp or a decal is stuck to is the void.)
        if places.iter().any(|p| !p.1) {
            places.retain(|p| !p.1);
        }
        let gone = places.iter().all(|p| p.1);
        let places: Vec<DVec3> = places.into_iter().map(|p| p.0).collect();
        let mut cells: Vec<u32> = places.iter().map(|p| space.at(*p)).collect();
        cells.sort_unstable();
        cells.dedup();
        Seed {
            must: w.must,
            cells,
            places,
            gone,
        }
    };
    who.iter().map(seed).collect()
}

/// The most floors whose air is told from the rest, in an open map.
const FLOORS: usize = 160;

/// Right up from a flat thing with these corners, to `top`.
fn column(floor: &[DVec3], from: f64, top: f64) -> Body {
    let flat = |y: f64| floor.iter().map(|p| DVec3::new(p.x, y, p.z)).collect::<Vec<_>>();
    let (low, high) = (flat(from), flat(top));
    let up = DVec3::new(0.0, 1.0, 0.0);
    let mid = cells::middle(&low);
    let mut sides = vec![
        (Plane { n: -up, d: -from }, low.clone()),
        (Plane { n: up, d: top }, high.clone()),
    ];
    for i in 0..low.len() {
        let k = (i + 1) % low.len();
        let n = (low[k] - low[i]).cross(up).normalize_or_zero();
        if n.length_squared() < 0.5 {
            continue;
        }
        let n = if n.dot(mid - low[i]) > 0.0 { -n } else { n };
        sides.push((Plane { n, d: n.dot(low[i]) }, vec![low[i], low[k], high[k], high[i]]));
    }
    let (mut lo, mut hi) = (low[0], high[0]);
    for p in &low {
        lo = lo.min(*p);
        hi = hi.max(DVec3::new(p.x, top, p.z));
    }
    Body {
        sides,
        lo,
        hi,
        window: true,
    }
}

/// The floor a brush has: its side that looks up, if anybody can stand there.
fn floor(i: &Item) -> Option<&FaceOf> {
    let f = i.faces.iter().max_by(|a, b| a.at.n.y.total_cmp(&b.at.n.y))?;
    (f.at.n.y > 0.7 && cells::width(&f.pts) >= STRIDE).then_some(f)
}

/// The floors `feet` are on, the largest first.
fn stood_on<'a>(bodies: &[&'a Item], feet: &[DVec3]) -> Vec<&'a FaceOf> {
    let on = fio_par::map(bodies, 8, |i| {
        let i: &'a Item = i;
        let f = floor(i)?;
        let (lo, hi) = i.shape.bounds();
        let over = |p: &DVec3| {
            p.x > lo.x
                && p.x < hi.x
                && p.z > lo.z
                && p.z < hi.z
                && (0.0..EYES + 8.0).contains(&f.at.off(*p))
                && i.faces.iter().all(|s| s.at.n.y.abs() > 0.1 || s.at.off(*p) < 0.0)
        };
        let size = (hi.x - lo.x) * (hi.z - lo.z);
        feet.iter().any(over).then_some((size, f))
    });
    let mut on: Vec<(f64, &FaceOf)> = on.into_iter().flatten().collect();
    on.sort_by(|a, b| b.0.total_cmp(&a.0));
    on.into_iter().take(FLOORS).map(|f| f.1).collect()
}

/// The cells that are the void's for certain: those the ball got to, most of
/// them, and those flat against a wall that open wide onto one.
fn sky(space: &Space, ball: &Ball) -> Vec<bool> {
    // How much of a cell is so: its corners, not to the very end, and twice
    // its middle.
    let most = |l: usize, so: &dyn Fn(DVec3) -> bool| {
        let corners = space.corners(l as u32);
        let mid = cells::middle(corners);
        let many = corners.iter().filter(|p| so(mid.lerp(**p, 0.7))).count();
        2 * (many + 2 * usize::from(so(mid))) > corners.len() + 2
    };
    let all = space.leaves.len();
    let mut sky = fio_par::map_range(all, 256, |l| {
        !space.leaves[l].solid && most(l, &|p| ball.reached(p))
    });
    let flat = fio_par::map_range(all, 256, |l| {
        !space.leaves[l].solid && !sky[l] && most(l, &|p| ball.unsure(p))
    });
    for _ in 0..3 {
        let more = fio_par::map_range(all, 256, |l| {
            let thick = space.thick(l as u32).max(GAP);
            let mut links = space.links(l as u32).iter();
            flat[l] && !sky[l] && links.any(|k| sky[k.to as usize] && k.width > thick)
        });
        sky.iter_mut().zip(more).for_each(|(s, m)| *s |= m);
    }
    sky
}

/// The closed rooms of a map with nobody in it, by a place in each: where the
/// void has only holes to, if any.
fn rooms(space: &Space, sky: &[bool]) -> Vec<Seed> {
    let open = |l: u32| is_open(&space.leaves[l as usize], &[]) && !sky[l as usize];
    let mut done = vec![false; space.leaves.len()];
    let mut out = Vec::new();
    for l in 0..space.leaves.len() as u32 {
        if done[l as usize] || !open(l) {
            continue;
        }
        let part = space.room(l, &open);
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        let mut largest = (0.0, l);
        for &i in &part {
            done[i as usize] = true;
            let (mut a, mut b) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
            for p in space.corners(i) {
                (a, b) = (a.min(*p), b.max(*p));
            }
            let s = b - a;
            if s.x * s.y * s.z > largest.0 {
                largest = (s.x * s.y * s.z, i);
            }
            (lo, hi) = (lo.min(a), hi.max(b));
        }
        if (0..3).all(|k| hi[k] - lo[k] >= ROOM[k]) {
            out.push(Seed {
                must: false,
                gone: false,
                cells: vec![largest.1],
                places: vec![cells::middle(space.corners(largest.1))],
            });
        }
    }
    out
}

/// What the work tells while it is at it.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// Something is known to be inside, or not to be: so many new cells (none:
    /// brushes), and what of the picture they cover that was not covered.
    Found {
        inside: bool,
        cells: usize,
        spans: Vec<Vec<Span>>,
    },
    /// So many faces are looked at, for whether they look at the inside.
    Faces(usize),
}

type Tell<'a> = &'a (dyn Fn(Told) + Sync);

/// The picture as it grows, and who is told of it.
struct Drawing<'a> {
    picture: Picture,
    tell: Tell<'a>,
}

impl Drawing<'_> {
    fn add(&mut self, inside: bool, cells: usize, mut spans: Vec<Vec<Span>>) {
        let bit = if inside { picture::INSIDE } else { picture::OUTSIDE };
        spans.retain(|s| self.picture.mark(s, bit) > 0);
        if cells > 0 || !spans.is_empty() {
            (self.tell)(Told::Found {
                inside,
                cells,
                spans,
            });
        }
    }

    fn cells(&mut self, space: &Space, cells: &[u32], inside: bool) {
        let picture = &self.picture;
        let spans = fio_par::map(cells, 32, |&l| picture.spans(space.corners(l)));
        self.add(inside, cells.len(), spans);
    }
}

/// Where the inside is seen from: a tree of its cells, to ask whether any of
/// it is before a face.
struct Crowd<'a> {
    space: &'a Space,
    /// Cells that lie near each other, and the box about them.
    heaps: Vec<(Vec<u32>, DVec3, DVec3)>,
}

impl Crowd<'_> {
    fn of<'a>(space: &'a Space, whose: &[Whose]) -> Crowd<'a> {
        let all = (0..whose.len() as u32).filter(|l| whose[*l as usize] == Whose::Inside);
        let all: Vec<u32> = all.collect();
        let heap = |cells: &[u32]| {
            let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
            for p in cells.iter().flat_map(|l| space.corners(*l)) {
                (lo, hi) = (lo.min(*p), hi.max(*p));
            }
            (cells.to_vec(), lo, hi)
        };
        Crowd {
            space,
            heaps: all.chunks(32).map(heap).collect(),
        }
    }

    fn any_before(&self, face: &Plane) -> bool {
        self.heaps.iter().any(|(cells, lo, hi)| {
            let (c, h) = ((*lo + *hi) * 0.5, (*hi - *lo) * 0.5);
            face.off(c) + face.n.abs().dot(h) > 0.1
                && cells
                    .iter()
                    .flat_map(|l| self.space.corners(*l))
                    .any(|p| face.off(*p) > 0.1)
        })
    }
}

// -- the check ---------------------------------------------------------------------

/// The most places of one sort the check looks from.
const PLACES: usize = 1500;
/// Looks all round from each.
const ROUND: usize = 320;
/// The most times it is looked again.
const ROUNDS: usize = 12;
/// How many long looks from the hidden faces a round has (`stare`), and how
/// many each of them gets at the least and at the most.
const LOOKS: usize = 3_000_000;
const EACH: [usize; 2] = [2_000, 12_000];
/// And through each opening it has a way to, so many; no more than these.
const THROUGH: usize = 200;
const MOST: usize = 24_000;
/// What is so near a face that was seen is likely to be seen as well.
const NEAR: f64 = 400.0;

/// `list` thinned evenly to `most`.
fn thin<T: Clone>(list: &[T], most: usize) -> Vec<T> {
    let step = list.len().div_ceil(most).max(1);
    list.iter().step_by(step).cloned().collect()
}

/// Places all over the inside: where the players start and things are; in
/// the middle of its cells and in their corners; on a grid through all of
/// it, and at a player's eyes over the floor and by the walls there.
fn places(space: &Space, inside: &[bool], seeds: &[Seed], sight: &Sight) -> Vec<DVec3> {
    let in_it = |p: &DVec3| inside[space.at(*p) as usize];
    let mut out: Vec<DVec3> = seeds
        .iter()
        .flat_map(|s| thin(&s.places, PLACES))
        .filter(in_it)
        .collect();
    let cells: Vec<u32> = (0..space.leaves.len() as u32)
        .filter(|l| inside[*l as usize])
        .collect();
    out.extend(
        fio_par::map(&thin(&cells, PLACES), 64, |&l| {
            let corners = space.corners(l);
            let mid = cells::middle(corners);
            let mut at = vec![mid];
            let far = corners.iter().max_by(|a, b| {
                let d = |p: &DVec3| p.distance_squared(mid);
                d(a).total_cmp(&d(b))
            });
            at.extend(far.map(|p| mid.lerp(*p, 0.9)));
            at
        })
        .into_iter()
        .flatten()
        .filter(in_it),
    );
    let size = space.hi - space.lo;
    let step = (size.x * size.y * size.z / 400_000.0).cbrt().max(24.0);
    let many = [0, 1, 2].map(|k| (size[k] / step).ceil() as usize);
    let grid: Vec<DVec3> = fio_par::map_range(many[0], 2, |x| {
        let mut row = Vec::new();
        for y in 0..many[1] {
            for z in 0..many[2] {
                let i = DVec3::new(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
                let p = space.lo + i * step;
                if in_it(&p) {
                    row.push(p);
                }
            }
        }
        row
    })
    .into_iter()
    .flatten()
    .collect();
    out.extend(thin(&grid, PLACES));
    let down = DVec3::new(0.0, -1.0, 0.0);
    out.extend(
        fio_par::map(&thin(&grid, PLACES / 2), 64, |&p| {
            let floor = p.y - sight.far(p, down);
            let eyes = DVec3::new(p.x, floor + EYES, p.z);
            let mut at = vec![eyes];
            for d in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let d = DVec3::new(d.0, 0.0, d.1);
                let far = sight.far(eyes, d);
                if far < 1e5 {
                    at.push(eyes + d * (far - 6.0).max(0.0));
                }
            }
            at
        })
        .into_iter()
        .flatten()
        .filter(|p| p.is_finite() && in_it(p)),
    );
    out
}

/// Faces as (item, face), with where they were looked at from.
type Seen = BTreeMap<(usize, usize), DVec3>;
/// From where, and which way.
type Ray = (DVec3, DVec3);

/// The looks of the check from `places`, and those of them that met a face
/// nothing is drawn on. The others need not be looked along again when a face
/// comes back: that only hides more.
fn look(
    sight: &Sight,
    items: &[Item],
    gone: &[(usize, usize)],
    unsure: &(dyn Fn((usize, usize)) -> bool + Sync),
    places: &[DVec3],
    holes: &[Link],
    tell: &(dyn Fn(usize, usize) + Sync),
) -> (Vec<Ray>, usize) {
    let all = places.len() + gone.len() + holes.len();
    let done = std::sync::atomic::AtomicUsize::new(0);
    let one = || {
        let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n % 64 == 0 || n == all {
            tell(n, all);
        }
    };
    let round = sight::all_round(ROUND);
    let meets = |r: &Ray| sight.along(r.0, r.1).iter().any(Option::is_some);
    let mut found: Vec<(Vec<Ray>, usize)> = fio_par::map(places, 8, |&o| {
        one();
        let rays = round.iter().map(|d| (o, *d));
        (rays.filter(meets).collect(), ROUND)
    });
    let near = |k| if unsure(k) { 60 } else { 10 };
    found.extend(look_at(sight, items, gone, &near, places, &one));
    // And through every hole: what of the void is seen is seen through one.
    found.extend(fio_par::map(holes, 4, |h| {
        one();
        let from = some(places, h.at, 60, &|_| true);
        let about = sight::all_round((6 + h.width as usize / 8).min(40));
        let mut spots = vec![h.at];
        spots.extend(about.iter().map(|d| h.at + *d * (h.width * 0.4)));
        let rays = from.iter().flat_map(|o| spots.iter().map(|s| toward(*o, *s)));
        (rays.filter(meets).collect(), from.len() * spots.len())
    }));
    let looks = found.iter().map(|f| f.1).sum();
    (found.into_iter().flat_map(|f| f.0).collect(), looks)
}

fn toward(o: DVec3, p: DVec3) -> Ray {
    (o, (p - o).normalize_or_zero())
}

/// The `near` places nearest to `mid` and as many all over, of those `may`
/// lets.
fn some(places: &[DVec3], mid: DVec3, near: usize, may: &dyn Fn(DVec3) -> bool) -> Vec<DVec3> {
    let all = places.iter().enumerate().filter(|(_, p)| may(**p));
    let mut all: Vec<(f64, usize)> = all.map(|(k, p)| (p.distance_squared(mid), k)).collect();
    let first = near.min(all.len());
    if first > 0 {
        all.select_nth_unstable_by(first - 1, |a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    }
    let mut from: Vec<usize> = all[..first].iter().map(|b| b.1).collect();
    from.sort_unstable();
    let mut rest: Vec<usize> = all[first..].iter().map(|b| b.1).collect();
    rest.sort_unstable();
    from.extend(thin(&rest, near));
    from.into_iter().map(|k| places[k]).collect()
}

/// Looks at each of these faces, at its corners, along its edges and in the
/// middle, from its front side: from the `near` places nearest to it and as
/// many all over. Those of them that met a face nothing is drawn on, and how
/// many there were.
fn look_at(
    sight: &Sight,
    items: &[Item],
    these: &[(usize, usize)],
    near: &(dyn Fn((usize, usize)) -> usize + Sync),
    places: &[DVec3],
    one: &(dyn Fn() + Sync),
) -> Vec<(Vec<Ray>, usize)> {
    fio_par::map(these, 16, |&(i, f)| {
        one();
        let near = near((i, f));
        let f = &items[i].faces[f];
        let mid = cells::middle(&f.pts);
        let mut spots = vec![mid];
        for k in 0..f.pts.len().min(8) {
            let (p, q) = (f.pts[k], f.pts[(k + 1) % f.pts.len()]);
            for s in [p, (p + q) * 0.5] {
                let far = s.distance(mid);
                spots.push(s.lerp(mid, (0.4 / far.max(1e-9)).clamp(0.02, 0.5)));
            }
        }
        let from = some(places, mid, near, &|p| f.at.off(p) > 0.05);
        let rays = from.iter().flat_map(|o| spots.iter().map(|s| toward(*o, *s)));
        let meets = |r: &Ray| sight.along(r.0, r.1).iter().any(Option::is_some);
        (rays.filter(meets).collect(), from.len() * spots.len())
    })
}

/// The middle of the first of them, and whose it is.
fn told(items: &[Item], s: &Seen) -> Option<(DVec3, String)> {
    let &(i, f) = s.keys().next()?;
    Some((cells::middle(&items[i].faces[f].pts), items[i].name.clone()))
}

/// [`look`]'s round about once more, each from somewhere else on the way to
/// what is seen from the place: another height, another corner.
fn again(
    sight: &Sight,
    space: &Space,
    inside: &[bool],
    places: &[DVec3],
    round: u64,
) -> (Vec<Ray>, usize) {
    let all = sight::all_round(ROUND);
    let found: Vec<Vec<Ray>> = fio_par::map_range(places.len(), 8, |k| {
        // The same looks round about, turned at random.
        let mut dice = Dice((round << 40) ^ (k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (x, other, away) = (dice.way(), dice.way(), dice.way());
        let z = x.cross(other).normalize_or_zero();
        let y = z.cross(x);
        let turn = |d: &DVec3| x * d.x + y * d.y + z * d.z;
        let to = places[k] + away * (sight.far(places[k], away).min(4096.0) * 0.95 * dice.next());
        let o = if inside[space.at(to) as usize] { to } else { places[k] };
        let rays = all.iter().map(|d| (o, turn(d)));
        rays.filter(|r| sight.along(r.0, r.1).iter().any(Option::is_some)).collect()
    });
    (found.concat(), places.len() * ROUND)
}

/// Looks at the faces of `gone` near those that were `seen`, from where these
/// were.
fn beside(sight: &Sight, items: &[Item], seen: &Seen, gone: &BTreeSet<(usize, usize)>) -> Vec<Ray> {
    let mid = |k: &(usize, usize)| cells::middle(&items[k.0].faces[k.1].pts);
    let gone: Vec<((usize, usize), DVec3)> = gone.iter().map(|k| (*k, mid(k))).collect();
    let seen: Vec<(DVec3, DVec3)> = seen.iter().map(|(k, o)| (mid(k), *o)).collect();
    fio_par::map(&seen, 4, |(at, o)| {
        let near = gone.iter().filter(|(k, m)| {
            m.distance_squared(*at) < NEAR * NEAR && items[k.0].faces[k.1].at.off(*o) > 0.05
        });
        let to = near.flat_map(|(k, m)| {
            let pts = items[k.0].faces[k.1].pts.iter();
            std::iter::once(*m).chain(pts.map(|p| p.lerp(*m, 0.05))).collect::<Vec<_>>()
        });
        let rays = to.map(|p| (*o, (p - *o).normalize_or_zero()));
        rays.filter(|r| sight.along(r.0, r.1).iter().any(Option::is_some)).collect::<Vec<_>>()
    })
    .concat()
}

/// The [`Look::Gone`] faces seen along `rays`, and the [`Look::Bare`] ones.
///
/// One that is not `real`, no air being before it, is met only if a look right
/// beside this one meets it too: between two walls that touch there is no way
/// through, but for the reckoning of a look right along the line.
fn met(sight: &Sight, rays: &[Ray], real: &(dyn Fn((u32, u32)) -> bool + Sync)) -> [Seen; 2] {
    let all = fio_par::map(rays, 64, |r| {
        let mut met = sight.along(r.0, r.1);
        let a = r.1.cross(if r.1.y.abs() < 0.9 { DVec3::Y } else { DVec3::X }).normalize_or_zero();
        let b = r.1.cross(a);
        for (k, who) in met.iter_mut().enumerate() {
            let beside = |t: f64| sight.along(r.0 + (a * t.cos() + b * t.sin()) * 0.05, r.1)[k] == *who;
            if who.is_some_and(|w| !real(w)) && ![0.4, 2.5, 4.6].into_iter().any(beside) {
                *who = None;
            }
        }
        met
    });
    let mut seen = [Seen::new(), Seen::new()];
    for (r, met) in rays.iter().zip(all) {
        for (k, who) in met.into_iter().enumerate() {
            if let Some((i, f)) = who {
                seen[k].entry((i as usize, f as usize)).or_insert(r.0);
            }
        }
    }
    seen
}

/// Those of the looks that meet a face nothing is drawn on.
fn through(sight: &Sight, rays: Vec<Ray>) -> Vec<Ray> {
    let is = fio_par::map(&rays, 64, |r| sight.along(r.0, r.1).iter().any(Option::is_some));
    rays.into_iter().zip(is).filter(|r| r.1).map(|r| r.0).collect()
}

// -- the command -------------------------------------------------------------------

/// What is to become of a face.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Goes {
    gone: bool,
    /// It is to the void, not covered.
    void: bool,
    /// The picture settled it.
    picture: bool,
    /// Air touches it: it is not only covered by what lies against it.
    air: bool,
    /// The picture and the cells disagree: it goes if the check sees nothing
    /// of it from many more places than it looks at others from.
    unsure: bool,
    /// It has nodraw already ([`FaceOf::old`]).
    old: bool,
    /// None of the inside is right before it.
    out: bool,
}

/// The map as Autocaulk needs it, to be worked out on another thread.
pub struct Job {
    items: Arc<Vec<Item>>,
    /// What only stops a player: clip brushes.
    walls: Vec<Shape>,
    who: Vec<Who>,
    /// Water, glass, doors and the like: they are no walls, but in the picture.
    seen: Vec<(DVec3, DVec3)>,
    /// Where the terrains lie, from corner to corner.
    ground: Vec<[[f64; 2]; 2]>,
    selection: bool,
    revision: u64,
}

/// What [`Job::work`] found, and what [`Editor::apply_caulk`] does.
pub struct Plan {
    items: Arc<Vec<Item>>,
    /// The brushes somebody looks into by a face that is not drawn.
    opened: Vec<bool>,
    space: Space,
    seeds: Vec<Seed>,
    goes: Vec<Vec<Goes>>,
    /// Where the check looks from, and the openings it looks through.
    from: Vec<bool>,
    holes: Vec<Link>,
    /// The corners of all of these.
    gaps: Vec<Vec<DVec3>>,
    /// The cells air gets to, however narrow the way.
    air: Vec<bool>,
    /// Where players stand: their eyes.
    feet: Vec<DVec3>,
    revision: u64,
    whose: Vec<Whose>,
    void: Vec<f64>,
    /// What would be done; nothing is checked yet.
    pub report: Report,
    /// The shape of the map.
    pub picture: Picture,
}

impl Plan {
    /// Whose a place of the map is, and how wide the void's way there is.
    pub fn tell_of(&self, p: DVec3) -> String {
        let l = self.space.at(p) as usize;
        format!("{:?}, the void's way there {:.1} wide", self.whose[l], self.void[l])
    }
}

impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plan").field("report", &self.report).finish_non_exhaustive()
    }
}

impl PartialEq for Plan {
    fn eq(&self, o: &Self) -> bool {
        self.revision == o.revision && self.report == o.report
    }
}

impl Editor {
    /// What there is to work on: the selected brushes, all with none selected.
    pub fn caulk_job(&self) -> Job {
        self.caulk_job_with(true)
    }

    /// With `give_back`, faces that have nodraw or caulk already are looked at
    /// too: one that looks at the inside gets the texture most of its brush
    /// has.
    pub fn caulk_job_with(&self, give_back: bool) -> Job {
        let chosen: HashSet<usize> = self
            .selection
            .iter()
            .filter_map(|o| match o {
                fio_world::ObjectRef::Brush(h) => self.world.brushes.row(*h),
                _ => None,
            })
            .collect();
        // In the order they lie in the map: what comes of it does not depend on
        // which of them was made first.
        let first = |a: DVec3, b: DVec3| {
            let by = |k: usize| a[k].total_cmp(&b[k]);
            by(0).then(by(1)).then(by(2))
        };
        let mut items = self.caulk_items(&chosen, give_back);
        items.sort_by(|a, b| {
            let (a, b) = (a.shape.bounds(), b.shape.bounds());
            first(a.0, b.0).then(first(a.1, b.1))
        });
        let mut who = self.caulk_who();
        who.sort_by(|a, b| b.must.cmp(&a.must).then(first(a.at, b.at)));
        Job {
            items: Arc::new(items),
            walls: self.caulk_walls(),
            who,
            seen: self.caulk_seen(),
            ground: self.caulk_ground(),
            selection: !chosen.is_empty(),
            revision: self.revision,
        }
    }

    /// The map is as it was when `plan` was made.
    pub fn caulk_fits(&self, plan: &Plan) -> bool {
        self.revision == plan.revision
    }
}

impl Job {
    pub fn brushes(&self) -> usize {
        self.items.len()
    }

    /// Only selected brushes are to be done.
    pub fn selection(&self) -> bool {
        self.selection
    }

    /// The picture of the map with nothing found yet: its shape and size.
    pub fn picture(&self) -> Picture {
        let all = self.items.iter().map(|i| i.shape.bounds()).chain(self.seen.iter().copied());
        let ground = self.ground.iter().map(|[a, b]| (DVec3::new(a[0], 0.0, a[1]), DVec3::new(b[0], 0.0, b[1])));
        let both = |a: (DVec3, DVec3), b: (DVec3, DVec3)| (a.0.min(b.0), a.1.max(b.1));
        let (lo, hi) = all.chain(ground).reduce(both).unwrap_or_default();
        Picture::new(lo, hi)
    }

    /// The map is as it was when this was made of it.
    pub fn fits(&self, ed: &Editor) -> bool {
        self.revision == ed.revision
    }

    /// Find the inside, and the faces that do not look at it. Changes
    /// nothing. `tell` hears how it goes.
    pub fn work(self, tell: Tell) -> Plan {
        // Every brush is whole at first. One that is seen into, by a face with
        // nothing drawn on it, is not from then on.
        let mut opened = vec![false; self.items.len()];
        loop {
            match self.try_with(&opened, tell) {
                Ok(plan) => return plan,
                Err(more) => opened.iter_mut().zip(more).for_each(|(o, m)| *o |= m),
            }
        }
    }

    /// Or which other brushes are seen into.
    fn try_with(&self, into: &[bool], tell: Tell) -> Result<Plan, Vec<bool>> {
        let mut draw = Drawing {
            picture: self.picture(),
            tell,
        };
        let items = self.items.clone();
        let (who, ground, selection, revision) = (&self.who, &self.ground, self.selection, self.revision);
        let mut report = Report {
            selection,
            ..Default::default()
        };
        let at_item: Vec<usize> = (0..items.len()).filter(|i| items[*i].role.blocks).collect();
        let bodies: Vec<&Item> = at_item.iter().map(|i| &items[*i]).collect();
        let cut: Vec<Body> = bodies
            .iter()
            .zip(&at_item)
            .map(|(i, k)| {
                let (lo, hi) = i.shape.bounds();
                Body {
                    sides: i.faces.iter().map(|f| (f.at, f.pts.clone())).collect(),
                    lo,
                    hi,
                    window: into[*k],
                }
            })
            .collect();
        let brushes = fio_par::map(&bodies, 64, |i| draw.picture.spans(i.shape.verts()));
        draw.add(false, 0, brushes);
        let mut space = Space::of(&cut);
        // (Only brushes are in the way until here.)
        let mut opened: Vec<bool> = at_item.iter().map(|i| into[*i]).collect();
        let solids: Vec<ball::Solid> = cut
            .iter()
            .map(|b| ball::Solid {
                sides: b.sides.iter().map(|s| &s.0).collect(),
                lo: b.lo,
                hi: b.hi,
            })
            .collect();
        let ball = Ball::roll(&solids, space.lo + DVec3::splat(cells::RIM), space.hi - DVec3::splat(cells::RIM));
        let mut sky = sky(&space, &ball);
        let mut void = space.void(&|l| is_open(&space.leaves[l as usize], &opened));
        let out = |s: &Seed| s.gone || s.places.iter().all(|p| ball.reached(*p));

        // Who the inside begins with.
        let mut seeds = seeds(who, &space, &ball);
        seeds.retain(|s| !s.cells.is_empty());
        if seeds.iter().any(|s| s.must || !out(s)) {
            seeds.retain(|s| s.must || !out(s));
        } else {
            let rooms = rooms(&space, &sky);
            if !rooms.is_empty() {
                seeds = rooms;
            }
        }
        let widest = |seeds: &[Seed], void: &[f64]| {
            let all = seeds.iter().flat_map(|s| s.cells.iter());
            all.map(|&l| void[l as usize]).fold(0.0, f64::max)
        };
        let mut leak = widest(&seeds, &void);
        let mut on_foot = Vec::new();
        if leak >= GAP {
            on_foot = stand(&items, self.walls.clone(), &seeds, &space);
        }
        let under_the_sky = !ground.is_empty() || seeds.iter().any(out);
        if under_the_sky {
            // The air over the floors is told from the air beside them.
            let (low, high) = (space.lo.y + cells::RIM, space.hi.y - cells::RIM + 2.0 * EYES);
            let floors = stood_on(&bodies, &on_foot);
            let mut columns: Vec<Body> = Vec::new();
            for [a, b] in ground {
                let at = |x: usize, z: usize| DVec3::new([a, b][x][0], 0.0, [a, b][z][1]);
                columns.push(column(&[at(0, 0), at(1, 0), at(1, 1), at(0, 1)], low - EYES, high));
            }
            columns.extend(floors.iter().map(|f| {
                let from = f.pts.iter().map(|p| p.y).fold(f64::MAX, f64::min);
                column(&f.pts, from, high)
            }));
            opened.resize(bodies.len() + columns.len(), true);
            space = Space::of(&cut.iter().cloned().chain(columns).collect::<Vec<_>>());
            for s in &mut seeds {
                s.cells = s.places.iter().map(|p| space.at(*p)).collect();
            }
            sky = self::sky(&space, &ball);
            void = space.void(&|l| is_open(&space.leaves[l as usize], &opened));
            // Over a terrain everywhere is where players are; over a floor
            // they are where they get to, and what is as low as they are is
            // not the sky.
            let first = bodies.len() + ground.len();
            let mut on_ground = Seed {
                must: true,
                gone: false,
                cells: Vec::new(),
                places: Vec::new(),
            };
            for l in 0..space.leaves.len() as u32 {
                let over = space.leaves[l as usize].windows.iter().map(|w| *w as usize);
                let terrain = over.clone().any(|w| w >= bodies.len() && w < first);
                if terrain && sky[l as usize] {
                    on_ground.cells.push(l);
                    on_ground.places.push(cells::middle(space.corners(l)));
                }
                let tops = over.filter(|w| *w >= first).map(|w| {
                    let pts = floors[w - first].pts.iter();
                    pts.map(|p| p.y).fold(f64::MIN, f64::max)
                });
                let low = space.corners(l).iter().map(|p| p.y).fold(f64::MAX, f64::min);
                sky[l as usize] &= low >= tops.fold(f64::MIN, f64::max) + EYES;
            }
            seeds.push(on_ground);
        }
        // (There are two places for each: at the eyes, and low.)
        let feet: Vec<DVec3> = (on_foot.windows(2))
            .filter(|w| w[0].x == w[1].x && w[0].z == w[1].z && (w[0].y - w[1].y - EYES + 24.0).abs() < 0.01)
            .map(|w| w[0])
            .collect();
        if !on_foot.is_empty() {
            seeds.push(Seed {
                must: true,
                gone: false,
                cells: on_foot.iter().map(|p| space.at(*p)).collect(),
                places: on_foot,
            });
        }
        if under_the_sky {
            leak = leak.max(widest(&seeds, &void));
        }
        report.no_room = seeds.iter().all(|s| s.cells.is_empty());

        // The inside and the void.
        let mut from: Vec<u32> = seeds.iter().flat_map(|s| s.cells.iter().copied()).collect();
        if report.no_room {
            from = (0..space.leaves.len() as u32)
                .filter(|l| is_open(&space.leaves[*l as usize], &opened))
                .collect();
        }
        let whose = {
            let open = |l: u32| is_open(&space.leaves[l as usize], &opened);
            let mut whose = space.part(&from, GAP, &sky, &open, &mut |cells, void| draw.cells(&space, cells, !void));
            if !report.no_room {
                space.trim(&mut whose, &from);
            }
            whose
        };
        // A brush with a face that is not drawn is looked into, if that face is
        // seen: by a look, for one that only lies at a crack somewhere would
        // open all that is behind it.
        let bare_ones = |i: usize| -> Vec<(usize, usize)> {
            let faces = bodies[i].faces.iter().enumerate();
            let there = faces.filter(|(_, f)| f.bare && !opened[i]).filter(|(_, f)| {
                let mut seen = false;
                space.touch(f.pts.clone(), f.at.n, &mut |l, p| {
                    seen |= whose[l as usize] == Whose::Inside && cells::width(p) >= GAP;
                });
                seen
            });
            there.map(|(f, _)| (at_item[i], f)).collect()
        };
        let these = fio_par::map_range(bodies.len(), 64, bare_ones).concat();
        if !these.is_empty() {
            let sight = Sight::new(items.iter().map(Item::looks).collect());
            let inside: Vec<bool> = whose.iter().map(|w| w.inside()).collect();
            let from = places(&space, &inside, &seeds, &sight);
            let rays = look_at(&sight, &items, &these, &|_| 60, &from, &|| {});
            let rays: Vec<Ray> = rays.into_iter().flat_map(|r| r.0).collect();
            let mut more = vec![false; items.len()];
            for k in met(&sight, &rays, &|_| true)[1].keys() {
                more[k.0] |= items[k.0].role.blocks && !into[k.0];
            }
            if more.contains(&true) {
                return Err(more);
            }
        }
        // (Some of it was the inside's for a while.)
        let inside: Vec<u32> = (0..whose.len() as u32)
            .filter(|l| whose[*l as usize] == Whose::Inside)
            .collect();
        draw.picture.redraw(fio_par::map(&inside, 64, |&l| draw.picture.spans(space.corners(l))));
        let holes: Vec<Link> = (0..space.leaves.len() as u32)
            .filter(|l| whose[*l as usize].inside())
            .flat_map(|l| space.links(l).iter())
            .filter(|k| whose[k.to as usize].void())
            .copied()
            .collect();
        if leak >= GAP {
            report.leak = Some(Leak {
                width: leak,
                open: under_the_sky,
                holes: together(&holes),
            });
        }

        // Which faces nobody can see.
        tell(Told::Faces(items.iter().map(|i| i.faces.len()).sum()));
        let crowd = under_the_sky.then(|| Crowd::of(&space, &whose));
        // All the air there is a way to, however narrow.
        let mut airy: Vec<bool> = whose.iter().map(|w| *w != Whose::Nobodys).collect();
        let mut todo: Vec<u32> = (0..airy.len() as u32).filter(|l| airy[*l as usize]).collect();
        while let Some(l) = todo.pop() {
            for k in space.links(l) {
                let to = k.to as usize;
                if !airy[to] && !space.leaves[to].solid {
                    airy[to] = true;
                    todo.push(k.to);
                }
            }
        }
        let map = (!report.no_room).then(|| draw.picture.known());
        let goes: Vec<Vec<Goes>> = fio_par::map(&items, 64, |i| {
            let face = |f: &FaceOf| {
                let least = (cells::width(&f.pts) * 0.5).min(cells::EPS * 1.5);
                let (mut seen, mut void, mut air) = (false, false, false);
                space.touch(f.pts.clone(), f.at.n, &mut |l, p| {
                    let of = whose[l as usize];
                    air |= airy[l as usize];
                    if of != Whose::Nobodys && cells::width(p) >= least {
                        (seen, void) = (seen | of.inside(), void | of.void());
                    }
                });
                let stays = Goes {
                    air,
                    out: !seen,
                    ..Default::default()
                };
                if !f.old && (!i.role.ours || !i.chosen || f.kept) {
                    return stays;
                }
                // (Under the sky all of the inside may look over the walls.)
                if void && crowd.as_ref().is_some_and(|c| c.any_before(&f.at)) {
                    return Goes { gone: f.old && !seen, old: f.old, ..stays };
                }
                let before = map.as_ref().map_or(Before::Some, |m| m.before(&f.pts, f.at.n));
                Goes {
                    // One they disagree about goes for now.
                    gone: !seen || before == Before::Nothing,
                    void: void || seen,
                    air,
                    picture: !seen && before == Before::Nothing,
                    unsure: match before {
                        Before::Nothing => seen,
                        Before::Wall => void && !seen,
                        Before::Some => false,
                    },
                    old: f.old,
                    out: !seen,
                }
            };
            // (One that had nodraw goes by the same rules, and stays without a
            // texture if there is none to give it.)
            let same = |f: &FaceOf| {
                let g = face(f);
                Goes { gone: g.gone || f.bare && f.old, old: f.old, ..g }
            };
            i.faces.iter().map(same).collect()
        });
        let many = |g: &dyn Fn(&Goes) -> bool| goes.iter().flatten().filter(|f| f.gone && !f.old && g(f)).count();
        (report.void, report.covered) = (many(&|g| g.void), many(&|g| !g.void));
        report.by_picture = many(&|g| g.picture);
        report.unsure = many(&|g| g.unsure);
        report.by_cells = many(&|g| !g.picture && !g.unsure);
        report.given_back = goes.iter().flatten().filter(|g| g.old && !g.gone).count();
        let faces = |f: &dyn Fn(&&FaceOf) -> bool| -> Vec<usize> {
            let all = items.iter().flat_map(|i| i.faces.iter());
            all.filter(f).map(|f| f.pts.len() - 2).collect()
        };
        report.already = faces(&|f| f.bare || f.old).len();
        let drawn: usize = faces(&|f| !f.bare && !f.old).iter().sum();
        report.triangles = (drawn, drawn);
        Ok(Plan {
            opened: into.to_vec(),
            from: whose.iter().map(|w| *w == Whose::Inside).collect(),
            gaps: space.openings(&|l| whose[l].inside()),
            holes: thin(&holes, PLACES),
            feet,
            air: airy,
            whose,
            void,
            space,
            seeds,
            goes,
            revision,
            report,
            picture: draw.picture,
            items,
        })
    }
}

/// The places `holes` are at, those near each other as one: the widest first.
fn together(holes: &[Link]) -> Vec<DVec3> {
    let mut all: Vec<&Link> = holes.iter().filter(|h| h.width >= GAP).collect();
    all.sort_by(|a, b| b.width.total_cmp(&a.width).then(a.to.cmp(&b.to)));
    let mut out: Vec<DVec3> = Vec::new();
    for h in all {
        if !out.iter().any(|p| p.distance(h.at) < 250.0) {
            out.push(h.at);
        }
    }
    out
}

/// How high a player gets by a jump, and how far apart the places are that
/// are tried.
const JUMP: f64 = 56.0;
const STRIDE: f64 = 32.0;
/// The most places tried.
const STEPS: usize = 60_000;

/// Where a player can get to on foot from where somebody is: a place at the
/// height of the eyes, and one at the knees, of every stand. Where there is
/// no floor nobody stands, so the void is not walked into.
fn stand(items: &[Item], mut walls: Vec<Shape>, seeds: &[Seed], space: &Space) -> Vec<DVec3> {
    walls.extend(items.iter().filter(|i| i.role.blocks).map(|i| {
        let (lo, hi) = i.shape.bounds();
        let sides = i.faces.iter().map(|f| (f.at, Look::Drawn)).collect();
        Shape { sides, lo, hi, stops: true }
    }));
    let solid = Sight::new(walls);
    let down = DVec3::new(0.0, -1.0, 0.0);
    let half = DVec3::new(ROOM[0] * 0.4, 0.0, ROOM[2] * 0.4);
    let fits = |feet: DVec3| {
        let head = DVec3::new(0.0, ROOM[1] - 8.0, 0.0);
        solid.free(feet - half, feet + half + head)
    };
    // The feet of who drops from there.
    let land = |p: DVec3| {
        let fall = solid.far(p + DVec3::new(0.0, 1.0, 0.0), down);
        (fall < 1e5).then(|| p + down * (fall - 1.5)).filter(|p| fits(*p))
    };
    let base = space.lo;
    let key = |p: DVec3| [(p - base).x / STRIDE, (p - base).y / 24.0, (p - base).z / STRIDE].map(|v| v.round() as i64);
    let on = |p: DVec3| {
        let k = key(p);
        DVec3::new(base.x + k[0] as f64 * STRIDE, p.y, base.z + k[2] as f64 * STRIDE)
    };
    let mut been = HashSet::new();
    let mut todo: std::collections::VecDeque<DVec3> = Default::default();
    for p in seeds.iter().flat_map(|s| s.places.iter()) {
        todo.extend(land(on(*p)).into_iter().chain(land(*p)).filter(|p| been.insert(key(*p))));
    }
    let mut out = Vec::new();
    while let Some(p) = todo.pop_front().filter(|_| out.len() < 2 * STEPS) {
        // (Right at the edge of a floor it might be the air beside it.)
        let beside = [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)];
        let mut near = beside.iter().map(|(x, z)| p + DVec3::new(*x, 0.0, *z));
        if near.all(|q| solid.far(q, down) < STRIDE) {
            out.extend([EYES, 24.0].map(|up| p + DVec3::new(0.0, up, 0.0)));
        }
        for (x, z) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let to = on(p + DVec3::new(x * STRIDE, 0.0, z * STRIDE));
            let up = [0.0, 18.0, 36.0, JUMP].into_iter();
            let Some(to) = up.map(|up| to + DVec3::new(0.0, up, 0.0)).find(|p| fits(*p)) else {
                continue;
            };
            todo.extend(land(to).filter(|p| been.insert(key(*p))));
        }
    }
    out.retain(|p| !space.leaves[space.at(*p) as usize].solid);
    out
}

/// Autocaulk's undo step, once its faces have nodraw: what is still to be
/// checked. [`Check::work`] looks (on any thread), [`Editor::caulk_put_back`]
/// ends it.
pub struct Check {
    plan: Arc<Plan>,
    /// (With those that had nodraw before.)
    gone: BTreeSet<(usize, usize)>,
    /// The snapshot: every brush that was changed, as it was.
    was: BTreeMap<usize, Map>,
    /// The brushes as they are drawn now.
    shapes: Vec<Shape>,
    revision: u64,
    step: bool,
}

/// What [`Check::work`] saw.
pub struct Checked {
    check: Check,
    back: BTreeSet<usize>,
    report: Report,
}

impl Editor {
    /// All of Autocaulk at once.
    pub fn autocaulk(&mut self) -> Report {
        let plan = Arc::new(self.caulk_job().work(&|_| {}));
        self.apply_caulk(&plan)
    }

    /// Give the faces of `plan` nodraw, look whether one of them can be seen,
    /// and give those that can what they had: one undo step.
    pub fn apply_caulk(&mut self, plan: &Arc<Plan>) -> Report {
        let checked = self.give_caulk(plan).work(&|_, _| {});
        self.caulk_put_back(checked)
    }

    /// Give the faces of `plan` nodraw: one undo step. The map must be the
    /// one it was made of ([`Editor::caulk_fits`]).
    pub fn give_caulk(&mut self, plan: &Arc<Plan>) -> Check {
        let items = &plan.items;
        let mut gone: BTreeSet<(usize, usize)> = BTreeSet::new();
        for (i, faces) in plan.goes.iter().enumerate() {
            let all = faces.iter().enumerate();
            gone.extend(all.filter(|(_, g)| g.gone).map(|(f, _)| (i, f)));
        }
        let all = (0..items.len()).filter(|i| plan.goes[*i].iter().any(|g| g.gone || g.old));
        let all: BTreeSet<usize> = all.collect();
        let was: BTreeMap<usize, Map> = all
            .iter()
            .map(|&i| (i, self.world.brushes.records[items[i].row].clone()))
            .collect();
        self.begin("Autocaulk");
        self.caulk(plan, &was, &gone, &all);
        let step = self.commit_net();
        Check {
            plan: plan.clone(),
            gone,
            was,
            shapes: items.iter().map(|i| self.as_seen(i)).collect(),
            revision: self.revision,
            step,
        }
    }

    /// Give the faces that were seen what they had, as part of the same undo
    /// step (or of one of their own, if the map was changed since; a brush
    /// that is not as Autocaulk left it is then not touched).
    pub fn caulk_put_back(&mut self, checked: Checked) -> Report {
        let Checked {
            check,
            back,
            report,
        } = checked;
        if back.is_empty() {
            return report;
        }
        let items = &check.plan.items;
        if check.step && self.revision == check.revision && check.gone.iter().all(|&(i, f)| check.plan.goes[i][f].old) && report.given_back == 0 {
            // All of it is as it was: no step.
            self.undo();
            self.history.redo.pop();
            return report;
        }
        if check.step && self.revision == check.revision {
            self.amend_top(|ed| ed.caulk(&check.plan, &check.was, &check.gone, &back));
            return report;
        }
        self.begin("Autocaulk");
        let same = |i: &usize| {
            let rec = self.world.brushes.records.get(items[*i].row);
            rec.is_some_and(|r| {
                let mut then = check.was[i].clone();
                items[*i].give(&mut then, &check.all_of(*i));
                *r == then
            })
        };
        let back = back.iter().copied().filter(same).collect();
        self.caulk(&check.plan, &check.was, &check.gone, &back);
        self.commit_net();
        report
    }

    /// Give the brushes `which` nodraw on the faces `gone` says, and on the
    /// others what they had: a texture, if they had none.
    fn caulk(
        &mut self,
        plan: &Plan,
        was: &BTreeMap<usize, Map>,
        gone: &BTreeSet<(usize, usize)>,
        which: &BTreeSet<usize>,
    ) {
        for &i in which {
            let mut rec = was[&i].clone();
            let (item, goes) = (&plan.items[i], &plan.goes[i]);
            let faces = gone.range((i, 0)..(i + 1, 0)).map(|g| g.1).filter(|f| !goes[*f].old);
            let faces: Vec<usize> = faces.collect();
            let back = (0..goes.len()).filter(|f| goes[*f].old && !gone.contains(&(i, *f)));
            if let Some(most) = item.most(&rec) {
                for f in back {
                    let edit = MaterialEdit::default().texture(most.as_str());
                    faces::set_face_material(&mut rec, &item.faces[f].key, &edit);
                }
            }
            item.give(&mut rec, &faces);
            let h = self.world.brushes.handle(item.row);
            self.edit_brush(h, |r| *r = rec);
        }
    }

    /// A brush as it is drawn now.
    fn as_seen(&self, i: &Item) -> Shape {
        let rec = &self.world.brushes.records[i.row];
        let looks: Vec<bool> = i.faces.iter().map(|f| bare(i.texture(rec, f))).collect();
        let nothing = !looks.contains(&false);
        let (lo, hi) = i.shape.bounds();
        let look = |bare| match (bare, nothing) {
            (false, _) => Look::Drawn,
            (true, false) => Look::Bare,
            (true, true) => Look::Air,
        };
        Shape {
            sides: i.faces.iter().zip(looks).map(|(f, bare)| (f.at, look(bare))).collect(),
            lo,
            hi,
            stops: i.role.blocks && !i.role.through,
        }
    }
}

impl Check {
    /// The faces of a brush that got nodraw.
    fn all_of(&self, i: usize) -> Vec<usize> {
        let faces = self.plan.goes[i].iter().enumerate();
        faces.filter(|(_, g)| g.gone && !g.old).map(|(f, _)| f).collect()
    }

    /// How many faces got nodraw.
    pub fn given(&self) -> usize {
        self.gone.iter().filter(|g| !self.plan.goes[g.0][g.1].old).count()
    }

    /// Look for them from all over the inside. `tell` hears how much of the
    /// looking is done, of how much.
    pub fn work(mut self, tell: &(dyn Fn(usize, usize) + Sync)) -> Checked {
        let plan = self.plan.clone();
        let (items, goes) = (&plan.items, &plan.goes);
        let mut report = plan.report.clone();
        let applied = self.given();
        let mut sight = Sight::new(std::mem::take(&mut self.shapes));
        for &(i, f) in &self.gone {
            sight.shapes[i].sides[f].1 = Look::Gone;
        }
        let from = places(&plan.space, &plan.from, &plan.seeds, &sight);
        let room = Room::of(&plan.space, &plan.from, &plan.air, &plan.feet, STRIDE * 0.5, [16.0 - EYES, JUMP]);
        // (Every face whole, but what is looked through already.)
        let mut whole = sight.shapes.clone();
        for (s, open) in whole.iter_mut().zip(&plan.opened) {
            s.stops &= !open;
            s.sides.iter_mut().for_each(|s| s.1 = Look::Drawn);
        }
        let whole = Sight::new(whole);
        report.places = from.len();
        // (What lies against another brush is met by the looks round about.)
        let in_air = |k: &(usize, usize)| goes[k.0][k.1].air;
        // What had nodraw before is looked at like what got it now: so a second
        // run looks just as the first did, and comes to the same.
        let had = items.iter().enumerate().filter(|(_, i)| i.role.blocks).flat_map(|(i, it)| {
            let faces = it.faces.iter().enumerate();
            faces.filter(|(_, f)| f.bare).map(move |(f, _)| (i, f))
        });
        let mut undrawn: BTreeSet<(usize, usize)> = self.gone.iter().copied().chain(had).collect();
        let mut wanted: BTreeSet<(usize, usize)> = undrawn.iter().copied().filter(in_air).collect();
        // Where the last faces were seen: there may be more there.
        let mut lately: Vec<DVec3> = Vec::new();
        let list: Vec<(usize, usize)> = wanted.iter().copied().collect();
        let real = |k: (u32, u32)| goes[k.0 as usize][k.1 as usize].air;
        // (How many rounds it takes is not known before.)
        let part = |p: f64| tell((p * 1000.0) as usize, 1000);
        let first = |n: usize, of: usize| part(0.3 * n as f64 / of.max(1) as f64);
        let (mut rays, looks) = look(&sight, items, &list, &|k| goes[k.0][k.1].unsure, &from, &plan.holes, &first);
        report.looks = looks;
        let mut back = BTreeSet::new();
        let mut bare = Seen::new();
        let mut again_all = false;
        // The looks that meet what is not drawn.
        let mut open: Vec<Ray> = Vec::new();
        // Then long looks from what is left of the faces air touches, till
        // none of them is seen.
        let start = |p: DVec3, round: u64| {
            [p.x, p.y, p.z].iter().fold(round, |a, v| {
                a.rotate_left(21) ^ ((v * 8.0).round() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            })
        };
        // What the outer faces have a way to: they are seen through these.
        let ways: BTreeMap<(usize, usize), Vec<&[DVec3]>> = {
            let outer: Vec<(usize, usize)> = wanted.iter().copied().filter(|k| goes[k.0][k.1].out).collect();
            let of = fio_par::map(&outer, 4, |&(i, f)| {
                let face = &items[i].faces[f];
                let mut dice = Dice(start(cells::middle(&face.pts) - plan.space.lo, 99));
                stare::openings_from(&face.pts, face.at.n, &plan.gaps, &whole, 12, &mut dice)
            });
            outer.into_iter().zip(of).collect()
        };
        let all: Vec<&[DVec3]> = plan.gaps.iter().map(Vec::as_slice).collect();
        // Until two whole rounds of new looks, from new places, find nothing.
        let mut quiet = 0;
        for round in 0..=ROUNDS {
            // (A face that comes back only hides more, or bares what is
            // behind it to a look that ended there.)
            loop {
                let [mut seen, mut more] = met(&sight, &rays, &real);
                // (An old one out in the void, seen through a window, or of a
                // brush with nothing drawn on it: it is left as it is.)
                let left = |k: &(usize, usize)| goes[k.0][k.1].old;
                let old: Vec<_> = seen.keys().copied().filter(|k| left(k)).collect();
                more.extend(old.into_iter().filter_map(|k| seen.remove(&k).map(|at| (k, at))));
                // (Then what is behind it is seen, too.)
                for (k, at) in more {
                    wanted.remove(&k);
                    sight.shapes[k.0].sides[k.1].1 = Look::Air;
                    bare.insert(k, at);
                    again_all = true;
                }
                if seen.is_empty() && !std::mem::take(&mut again_all) {
                    break;
                }
                for k in seen.keys() {
                    self.gone.remove(k);
                    wanted.remove(k);
                    undrawn.remove(k);
                    lately.push(cells::middle(&items[k.0].faces[k.1].pts));
                    back.insert(k.0);
                    sight.shapes[k.0].sides[k.1].1 = Look::Drawn;
                }
                rays.extend(beside(&sight, items, &seen, &undrawn));
            }
            // What was seen through a face that has come back is not.
            open.append(&mut rays);
            open = through(&sight, open);
            if round == ROUNDS {
                break;
            }
            part(1.0 - 0.7 * 0.7f64.powi(round as i32));
            let left: Vec<(usize, usize)> = wanted.iter().copied().collect();
            let each = (LOOKS / left.len().max(1)).clamp(EACH[0], EACH[1]);
            let near = std::mem::take(&mut lately);
            let done = std::sync::atomic::AtomicUsize::new(0);
            let found = fio_par::map(&left, 4, |&(i, f)| {
                let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if round == 0 && n % 16 == 0 {
                    part(0.3 + 0.5 * n as f64 / left.len() as f64);
                }
                let face = &items[i].faces[f];
                // (The same looks wherever it is in the list of brushes.)
                let mid = cells::middle(&face.pts);
                let close = |p: &DVec3| p.distance_squared(mid) < 4.0 * NEAR * NEAR;
                let each = if round == 0 || near.iter().any(close) { each } else { each / 8 };
                let (to, each) = match ways.get(&(i, f)) {
                    Some(w) if !w.is_empty() => {
                        let most = if round == 0 { MOST } else { MOST / 8 };
                        (w.as_slice(), each.max((w.len() * THROUGH).min(most)))
                    }
                    _ => (all.as_slice(), each),
                };
                let mid = mid - plan.space.lo + face.at.n;
                let mut dice = Dice(start(mid, round as u64));
                stare::from_a_face(&face.pts, face.at.n, &room, &whole, &sight, &from, to, each, &mut dice)
            });
            report.looks += found.iter().map(|f| f.1).sum::<usize>();
            rays = found.into_iter().filter_map(|f| f.0).collect();
            if met(&sight, &rays, &real).iter().all(Seen::is_empty) {
                let (new, looks) = again(&sight, &plan.space, &plan.from, &from, round as u64);
                report.looks += looks;
                rays.extend(new);
            }
            // (Twice nothing: a line of sight through a slit is a rare one.)
            quiet = if met(&sight, &rays, &real).iter().all(Seen::is_empty) { quiet + 1 } else { 0 };
            if quiet == 2 {
                open.append(&mut rays);
                break;
            }
        }
        open = through(&sight, open);
        let [left, _] = met(&sight, &open, &real);
        // All there is to say against it.
        (report.seen, report.seen_at) = (left.len(), told(items, &left));
        (report.bare, report.bare_at) = (bare.len(), told(items, &bare));
        let (old, gone): (BTreeSet<(usize, usize)>, BTreeSet<_>) =
            self.gone.iter().partition(|k| goes[k.0][k.1].old);
        report.put_back = applied - gone.len();
        let unsure = |k: &&(usize, usize)| goes[k.0][k.1].unsure;
        report.unsure_gone = gone.iter().filter(unsure).count();
        let void = |k: &&(usize, usize)| goes[k.0][k.1].void;
        report.void = gone.iter().filter(void).count();
        report.covered = gone.len() - report.void;
        let less: usize = gone.iter().map(|&(i, f)| items[i].faces[f].pts.len() - 2).sum();
        let more = goes.iter().enumerate().flat_map(|(i, g)| (0..g.len()).map(move |f| (i, f)));
        let more = more.filter(|k| goes[k.0][k.1].old && !old.contains(k));
        let more: usize = more.map(|(i, f)| items[i].faces[f].pts.len() - 2).sum();
        report.triangles.1 = report.triangles.0 + more - less;
        Checked {
            check: self,
            back,
            report,
        }
    }
}
