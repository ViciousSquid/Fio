//! A map written as a Quake-type `.map`: brushes, point lights and the
//! PlayerStart, for Quake, Half-Life, Quake 3 or Doom 3.
//!
//! * **Axes.** Fio's Y is up, theirs is Z: `(x, y, z)` becomes `(x, -z, y)`,
//!   a turn, so nothing is mirrored. One unit is one unit.
//! * **Brushes** are written face by face: three of its corners (Quake,
//!   Half-Life, Quake 3) or its plane (Doom 3). Triggers, clip, water, fog and
//!   gravity and section brushes are left out, and those hidden or switched off.
//! * **Textures** lie as Fio draws them (`mapview::face_uvs`). Half-Life's and
//!   Doom 3's formats say that exactly. Quake's and Quake 3's put a texture on
//!   along an axis: exact on faces square to one, and on a slope without the
//!   shear there may be.
//! * **Curves** are Quake 3's own kind (quadratic patches of 3 to 31 points a
//!   side), and only written for it.
//! * **Light volumes** are Doom 3's lights: a box and a centre. The others
//!   have none.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

use fio_geometry::convex::Face;
use fio_geometry::{brush, faces, kinds, patch, patch_mesh};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::World;

use crate::mapview::{self, UNLOADED_SIZE};

/// Whose `.map` it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Game {
    Quake,
    HalfLife,
    Quake3,
    Doom3,
}

impl Game {
    pub const ALL: [Game; 4] = [Game::Quake, Game::HalfLife, Game::Quake3, Game::Doom3];

    /// As Save As names it.
    pub fn label(self) -> &'static str {
        match self {
            Game::Quake => "Quake",
            Game::HalfLife => "Half-Life",
            Game::Quake3 => "Quake 3 (GtkRadiant)",
            Game::Doom3 => "Doom 3",
        }
    }

    /// What its files' names end with, before `.map`.
    pub fn ending(self) -> &'static str {
        match self {
            Game::Quake => "_Qconverted",
            Game::HalfLife => "_HLconverted",
            Game::Quake3 => "_Q3converted",
            Game::Doom3 => "_D3converted",
        }
    }
}

/// How many of each there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub brushes: usize,
    pub curves: usize,
    pub lights: usize,
    pub light_volumes: usize,
    pub player_starts: usize,
}

/// What a conversion writes and what it leaves out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub written: Counts,
    pub left_out: Counts,
    /// Things of every other kind: left out, whatever the game.
    pub others: usize,
}

/// `<map's name><ending>.map` (`untitled` for a map with no file).
pub fn file_name(map: Option<&Path>, game: Game) -> String {
    let stem = map
        .and_then(Path::file_stem)
        .map_or("untitled".into(), |s| s.to_string_lossy());
    format!("{stem}{}.map", game.ending())
}

/// A brush as it is converted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Brush,
    Curve,
    LeftOut,
}

fn truthy(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

fn part(rec: &Map) -> Part {
    // (By the record: what the editor streams out for now is on the map.)
    if ["hidden", "disabled", "is_trigger"]
        .iter()
        .any(|k| truthy(rec, k))
        || kinds::is_water_or_fog(rec)
        || kinds::is_gravity_volume(rec)
        || kinds::is_section(rec)
        || kinds::is_clip(rec)
    {
        Part::LeftOut
    } else if brush::is_curve(rec) {
        let drawn = patch::world_grid(rec)
            .is_some_and(|g| g.is_patch() && g.points.iter().all(|p| p.is_finite()));
        if drawn {
            Part::Curve
        } else {
            Part::LeftOut
        }
    } else {
        Part::Brush
    }
}

/// What [`convert`] would write, without writing it.
pub fn summary(world: &World, game: Game) -> Summary {
    walk(world, game, &mut |_| true)
}

/// What there is to write, one after another.
enum Item<'a> {
    Brush(&'a Map),
    Curve(&'a Map),
    Light(DVec3, &'a Map),
    Volume(DVec3, &'a Map),
    /// Whether it is the first: where the game begins.
    Start(DVec3, &'a Map, bool),
}

/// Hand `write` everything `game` takes, brushes first, and count it. A
/// brush it answers `false` for is counted as left out.
fn walk<'a>(world: &'a World, game: Game, write: &mut dyn FnMut(Item<'a>) -> bool) -> Summary {
    let mut out = Summary::default();
    let (written, left_out) = (&mut out.written, &mut out.left_out);
    for rec in &world.brushes.records {
        match part(rec) {
            Part::Brush if solid(rec).is_some() && write(Item::Brush(rec)) => written.brushes += 1,
            Part::Curve if game == Game::Quake3 && write(Item::Curve(rec)) => written.curves += 1,
            Part::Curve => left_out.curves += 1,
            _ => left_out.brushes += 1,
        }
    }
    let t = &world.things;
    let mut starts = Vec::new();
    for row in 0..t.len() {
        let (pos, props) = (t.pos[row], &t.props[row]);
        let sound = pos.is_finite();
        match &*t.kind[row] {
            "light" if sound => {
                write(Item::Light(pos, props));
                written.lights += 1;
            }
            "lightvolume" if sound && game == Game::Doom3 => {
                write(Item::Volume(pos, props));
                written.light_volumes += 1;
            }
            "light" => left_out.lights += 1,
            "lightvolume" => left_out.light_volumes += 1,
            "playerstart" if sound => starts.push((pos, props)),
            "playerstart" => left_out.player_starts += 1,
            _ => out.others += 1,
        }
    }
    // The one the game begins at goes first.
    starts.sort_by_key(|(_, p)| !truthy(p, "primary"));
    for (i, (pos, props)) in starts.into_iter().enumerate() {
        write(Item::Start(pos, props, i == 0));
        written.player_starts += 1;
    }
    out
}

/// The whole file. `size_of`: a texture's size in pixels, by its name.
pub fn convert(
    world: &World,
    game: Game,
    size_of: &mut dyn FnMut(&str) -> (u32, u32),
) -> (String, Summary) {
    let mut names = Names::default();
    let (mut brushes, mut entities) = (String::new(), String::new());
    let mut n = 0;
    let summary = walk(world, game, &mut |item| {
        match item {
            Item::Brush(rec) => {
                let Some(shape) = solid(rec) else {
                    return false;
                };
                write_brush(&mut brushes, rec, &shape, game, size_of, &mut names);
            }
            Item::Curve(rec) => {
                return write_curve(&mut brushes, rec, size_of, &mut names).is_some()
            }
            Item::Light(pos, props) => {
                n += 1;
                write_light(&mut entities, pos, props, game, n);
            }
            Item::Volume(pos, props) => {
                n += 1;
                write_volume(&mut entities, pos, props, n);
            }
            Item::Start(pos, props, first) => write_start(&mut entities, pos, props, game, first),
        }
        true
    });
    // (TrenchBroom knows the format by the first two lines. Doom 3's own
    // first line is its version.)
    let head = match game {
        Game::Quake => "// Game: Quake\n// Format: Standard\n",
        Game::HalfLife => "// Game: Half-Life\n// Format: Valve\n",
        Game::Quake3 => "// Game: Quake 3\n// Format: Quake3 (legacy)\n",
        Game::Doom3 => "Version 2\n",
    };
    let mut text = String::with_capacity(brushes.len() + entities.len() + 256);
    text.push_str(head);
    text.push_str("{\n\"classname\" \"worldspawn\"\n");
    match game {
        Game::HalfLife => text.push_str("\"mapversion\" \"220\"\n\"wad\" \"\"\n"),
        Game::Quake => text.push_str("\"wad\" \"\"\n"),
        _ => {}
    }
    text.push_str(&brushes);
    text.push_str("}\n");
    text.push_str(&entities);
    (text, summary)
}

// -- numbers and names --------------------------------------------------------

/// Fio's axes to the game's.
fn turned(p: DVec3) -> DVec3 {
    DVec3::new(p.x, -p.z, p.y)
}

/// `v` with at most `places` decimals, and no `-0`.
fn num(v: f64, places: usize) -> String {
    let mut s = format!("{v:.places$}");
    if s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    if s == "-0" {
        s.remove(0);
    }
    s
}

/// A scale, to twelve figures: far from the middle of the world a texture is
/// millions of its pixels along, and each is a share of them out.
fn scale(v: f64) -> String {
    let above = if v == 0.0 {
        0.0
    } else {
        v.abs().log10().floor()
    };
    num(v, (11.0 - above).clamp(0.0, 30.0) as usize)
}

fn point(p: DVec3) -> String {
    format!("{} {} {}", num(p.x, 6), num(p.y, 6), num(p.z, 6))
}

/// The names the textures go by: a file's name is no name in a `.map`.
#[derive(Default)]
struct Names {
    known: HashMap<String, String>,
    taken: HashSet<String>,
}

/// The longest name a WAD has room for.
const WAD_NAME: usize = 15;
/// Room in Quake 3's 64 bytes of path for `textures/`, `fio/` and `.tga`.
const PATH_NAME: usize = 44;

impl Names {
    fn of(&mut self, texture: &str, game: Game) -> String {
        let stem = faces::texture_stem(texture);
        if stem == "caulk" || faces::is_tool_texture(texture) && !faces::is_mirror_texture(texture)
        {
            return match (game, stem.as_str()) {
                (Game::Quake, _) => "skip",
                (Game::HalfLife, _) => "NULL",
                (Game::Quake3, "caulk") => "common/caulk",
                (Game::Quake3, _) => "common/nodraw",
                (Game::Doom3, "caulk") => "textures/common/caulk",
                (Game::Doom3, _) => "textures/common/nodraw",
            }
            .into();
        }
        if let Some(known) = self.known.get(texture) {
            return known.clone();
        }
        let (before, most) = match game {
            Game::Quake | Game::HalfLife => ("", WAD_NAME),
            Game::Quake3 => ("fio/", PATH_NAME),
            Game::Doom3 => ("textures/fio/", PATH_NAME),
        };
        let plain = |c: char| match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9' | '_' | '-') => c,
            _ => '_',
        };
        let mut name: String = stem.chars().map(plain).take(most).collect();
        if name.is_empty() {
            name.push_str("unnamed");
        }
        // Two that come out the same are told apart by a number.
        let short = name.clone();
        let mut n = 1;
        while !self.taken.insert(name.clone()) {
            n += 1;
            let end = format!("_{n}");
            name = short.chars().take(most - end.len()).collect::<String>() + &end;
        }
        let name = format!("{before}{name}");
        self.known.insert(texture.into(), name.clone());
        name
    }
}

// -- brushes --------------------------------------------------------------------

/// The farthest from the middle any of the games' worlds go.
const FARTHEST: f64 = 131_072.0;

/// A shape's faces, each plane's once (a brush may name one twice).
fn sides(shape: &fio_geometry::ConvexGeometry) -> Vec<Face<'_>> {
    let mut out: Vec<Face> = Vec::new();
    for f in shape.faces().filter(|f| f.indices.len() >= 3) {
        let corners = |f: &Face| {
            let mut c = f.indices.to_vec();
            c.sort_unstable();
            c
        };
        if !out
            .iter()
            .any(|o| o.normal.dot(f.normal) > 0.0 && corners(o) == corners(&f))
        {
            out.push(f);
        }
    }
    out
}

/// A brush's shape, if it is a closed one inside the world.
fn solid(rec: &Map) -> Option<std::sync::Arc<fio_geometry::ConvexGeometry>> {
    let s = brush::get_shape(rec, &brush::Solve).filter(|s| s.is_valid())?;
    let near = |p: &DVec3| p.is_finite() && p.to_array().iter().all(|c| c.abs() <= FARTHEST);
    let faces = sides(&s);
    // Closed: each edge has a face on both its sides.
    let mut open: HashSet<(u32, u32)> = HashSet::new();
    for f in &faces {
        for (i, &a) in f.indices.iter().enumerate() {
            let b = f.indices[(i + 1) % f.indices.len()];
            if !open.remove(&(b, a)) {
                open.insert((a, b));
            }
        }
    }
    let closed = faces.len() >= 4 && open.is_empty() && s.verts().iter().all(near);
    drop(faces);
    closed.then_some(s)
}

/// How a texture lies on a face: `s = u . p + at.0`, `t = v . p + at.1`, in
/// repeats of it, `t` down the picture; `p` in the game's axes.
struct Lie {
    u: DVec3,
    v: DVec3,
    at: (f64, f64),
}

/// Three corners of a face, the widest apart.
fn widest(pts: &[DVec3]) -> [usize; 3] {
    let n = pts.len();
    let far = |f: &dyn Fn(usize) -> f64| (0..n).max_by(|&a, &b| f(a).total_cmp(&f(b))).unwrap_or(0);
    let a = 0;
    let b = far(&|i| (pts[i] - pts[a]).length_squared());
    let c = far(&|i| (pts[b] - pts[a]).cross(pts[i] - pts[a]).length_squared());
    let mut out = [a, b, c];
    // In the ring's order: they turn as the face does.
    out.sort_unstable();
    out
}

fn lie(pts: &[DVec3], uvs: &[[f64; 2]], normal: DVec3) -> Lie {
    let [a, b, c] = widest(pts);
    let (e1, e2) = (pts[b] - pts[a], pts[c] - pts[a]);
    let area = e1.cross(e2).dot(normal);
    let along = |k: usize| {
        let (d1, d2) = (uvs[b][k] - uvs[a][k], uvs[c][k] - uvs[a][k]);
        let g = (e2.cross(normal) * d1 + normal.cross(e1) * d2) / area;
        if g.is_finite() {
            g
        } else {
            DVec3::ZERO
        }
    };
    if !uvs.iter().flatten().all(|c| c.is_finite()) {
        return Lie {
            u: DVec3::ZERO,
            v: DVec3::ZERO,
            at: (0.0, 0.0),
        };
    }
    let (u, v) = (along(0), along(1));
    Lie {
        u,
        v,
        at: (uvs[a][0] - u.dot(pts[a]), uvs[a][1] - v.dot(pts[a])),
    }
}

fn write_brush(
    out: &mut String,
    rec: &Map,
    shape: &fio_geometry::ConvexGeometry,
    game: Game,
    size_of: &mut dyn FnMut(&str) -> (u32, u32),
    names: &mut Names,
) {
    let convex = brush::brush_has_geometry(rec);
    let textured = faces::is_textured(rec);
    let vec = |k: &str| match rec.get(k).and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(0.0)),
        _ => [0.0; 3],
    };
    let at = (vec("pos"), vec("size"));
    out.push_str(if game == Game::Doom3 {
        "{\nbrushDef3\n{\n"
    } else {
        "{\n"
    });
    for face in sides(shape) {
        let mat = material(rec, &face, convex);
        let px = match textured && !faces::is_mirror_texture(&mat.texture) {
            true => size_of(&mat.texture),
            false => UNLOADED_SIZE,
        };
        let px = (f64::from(px.0.max(1)), f64::from(px.1.max(1)));
        let corners: Vec<DVec3> = face
            .indices
            .iter()
            .map(|&i| shape.mesh.verts[i as usize])
            .collect();
        let uvs = mapview::face_uvs(convex, at, &face, &corners, &mat, px);
        let pts: Vec<DVec3> = corners.iter().map(|p| turned(*p)).collect();
        let normal = square(turned(face.normal));
        let lie = lie(&pts, &uvs, normal);
        let name = names.of(&mat.texture, game);
        if game == Game::Doom3 {
            write_plane(out, &pts, normal, &lie, &name);
            continue;
        }
        // Clockwise, seen from outside.
        let [a, b, c] = widest(&pts);
        for i in [c, b, a] {
            let _ = write!(out, "( {} ) ", point(pts[i]));
        }
        let _ = match game {
            Game::HalfLife => write!(out, "{name} {}", valve(&lie, px, normal)),
            _ => write!(out, "{name} {}", standard(&lie, px, normal, &pts)),
        };
        // Quake 3's contents, flags and value: the shader has them.
        out.push_str(if game == Game::Quake3 {
            " 0 0 0\n"
        } else {
            "\n"
        });
    }
    out.push_str(if game == Game::Doom3 { "}\n}\n" } else { "}\n" });
}

fn material(rec: &Map, face: &Face, convex: bool) -> faces::Material {
    if convex {
        faces::plane_material(rec, face.record)
    } else {
        faces::box_material(rec, face.tag_str().unwrap_or(""))
    }
}

/// A normal without the dust of its sums: the games choose a texture's axes
/// by the signs of its parts.
fn square(n: DVec3) -> DVec3 {
    let part = |v: f64| if v.abs() < 1e-9 { 0.0 } else { v };
    let n = DVec3::new(part(n.x), part(n.y), part(n.z));
    n / n.length()
}

/// A distance along a texture, less its whole repeats.
fn wrapped(at: f64, size: f64) -> f64 {
    at.rem_euclid(size)
}

/// Valve 220: each way along the texture has an axis of its own.
fn valve(l: &Lie, px: (f64, f64), normal: DVec3) -> String {
    let (_, s, t) = base_axis(normal);
    let way = |g: DVec3, at: f64, size: f64, other: DVec3| {
        // Texels a unit.
        let long = g.length() * size;
        if long < 1e-9 {
            return (other, wrapped(at * size, size), 1.0);
        }
        (g * size / long, wrapped(at * size, size), 1.0 / long)
    };
    let (u, uo, us) = way(l.u, l.at.0, px.0, s);
    let (v, vo, vs) = way(l.v, l.at.1, px.1, t);
    let axis = |a: DVec3, at: f64| {
        let [x, y, z] = a.to_array().map(|c| num(c, 9));
        format!("[ {x} {y} {z} {} ]", num(at, 6))
    };
    format!(
        "{} {} 0 {} {}",
        axis(u, uo),
        axis(v, vo),
        scale(us),
        scale(vs)
    )
}

/// The tools' `baseaxis`: the normal a face goes by, and the ways of `s` and
/// `t` on it.
fn base_axis(n: DVec3) -> (usize, DVec3, DVec3) {
    let v = DVec3::new;
    let ways = [
        (v(0.0, 0.0, 1.0), 2),
        (v(0.0, 0.0, -1.0), 2),
        (v(1.0, 0.0, 0.0), 0),
        (v(-1.0, 0.0, 0.0), 0),
        (v(0.0, 1.0, 0.0), 1),
        (v(0.0, -1.0, 0.0), 1),
    ];
    let mut best = (0.0, 2);
    for (way, axis) in ways {
        if n.dot(way) > best.0 {
            best = (n.dot(way), axis);
        }
    }
    match best.1 {
        0 => (0, v(0.0, 1.0, 0.0), v(0.0, 0.0, -1.0)),
        1 => (1, v(1.0, 0.0, 0.0), v(0.0, 0.0, -1.0)),
        _ => (2, v(1.0, 0.0, 0.0), v(0.0, -1.0, 0.0)),
    }
}

/// Shift, turn and scale along the nearest axis (Quake, Quake 3).
fn standard(l: &Lie, px: (f64, f64), normal: DVec3, pts: &[DVec3]) -> String {
    let (axis, s, t) = base_axis(normal);
    // The same lie with nothing along the axis: off the face it differs, on
    // it, it does not. In texels a unit, along `s` and against `t`.
    let flat = |g: DVec3, size: f64| {
        let g = (g - normal * (g[axis] / normal[axis])) * size;
        (g.dot(s), -g.dot(t))
    };
    let (u, v) = (flat(l.u, px.0), flat(l.v, px.1));
    let long = u.0.hypot(u.1);
    let (turn, us) = if long < 1e-9 {
        (0.0, 1.0)
    } else {
        (u.1.atan2(u.0), 1.0 / long)
    };
    let (sin, cos) = turn.sin_cos();
    // How much of `v` is square to `u`; all of it, if hardly any is.
    let across = v.0 * sin - v.1 * cos;
    let long = v.0.hypot(v.1);
    let vs = if long < 1e-9 {
        1.0
    } else if across.abs() < 0.1 * long {
        1.0 / long.copysign(across)
    } else {
        1.0 / across
    };
    // It is right at the middle of the face, whatever is lost.
    let mid = pts.iter().fold(DVec3::ZERO, |a, p| a + *p) / pts.len() as f64;
    let (x, y) = (mid.dot(s), -mid.dot(t));
    let su = (l.u.dot(mid) + l.at.0) * px.0 - (x * cos + y * sin) / us;
    let sv = (l.v.dot(mid) + l.at.1) * px.1 - (x * sin - y * cos) / vs;
    format!(
        "{} {} {} {} {}",
        num(wrapped(su, px.0), 6),
        num(wrapped(sv, px.1), 6),
        num(turn.to_degrees(), 9),
        scale(us),
        scale(vs)
    )
}

/// Doom 3: the plane, and the lie along the two axes it derives from the
/// plane's normal (`ComputeAxisBase`), in repeats.
fn write_plane(out: &mut String, pts: &[DVec3], n: DVec3, l: &Lie, name: &str) {
    let d = -pts.iter().map(|p| n.dot(*p)).sum::<f64>() / pts.len() as f64;
    let (turn, tilt) = (n.y.atan2(n.x), -n.z.atan2(n.x.hypot(n.y)));
    let x = DVec3::new(-turn.sin(), turn.cos(), 0.0);
    let y = DVec3::new(
        -tilt.sin() * turn.cos(),
        -tilt.sin() * turn.sin(),
        -tilt.cos(),
    );
    let row = |g: DVec3, at: f64| {
        let [a, b, c] = [g.dot(x), g.dot(y), wrapped(at, 1.0)].map(|v| num(v, 9));
        format!("( {a} {b} {c} )")
    };
    let [a, b, c] = n.to_array().map(|v| num(v, 12));
    let _ = writeln!(
        out,
        "( {a} {b} {c} {} ) ( {} {} ) \"{name}\" 0 0 0",
        num(d, 6),
        row(l.u, l.at.0),
        row(l.v, l.at.1)
    );
}

// -- curves -----------------------------------------------------------------------

/// Where a curve's columns (or rows) of control points are along its
/// texture, so that the patch between them is where Fio draws it: on the
/// surface at the ends of each section, and in its middle.
fn controls(along: &[f64], points: usize) -> Vec<f64> {
    let sections = (points - 1) / 2;
    let sub = (along.len() - 1) / sections;
    let mut out = Vec::with_capacity(points);
    for s in 0..sections {
        let (a, b) = (along[s * sub], along[(s + 1) * sub]);
        let mid = (along[s * sub + sub / 2] + along[s * sub + sub.div_ceil(2)]) * 0.5;
        out.extend([a, 2.0 * mid - (a + b) * 0.5]);
    }
    out.push(along[along.len() - 1]);
    out
}

fn write_curve(
    out: &mut String,
    rec: &Map,
    size_of: &mut dyn FnMut(&str) -> (u32, u32),
    names: &mut Names,
) -> Option<()> {
    let g = patch::world_grid(rec)?;
    let near = |p: &DVec3| p.to_array().iter().all(|c| c.abs() <= FARTHEST);
    let m = patch_mesh::mesh_of(rec).filter(|_| g.points.iter().all(near))?;
    let mat = faces::face_material(rec, patch::FACE_KEY);
    let px = match faces::is_textured(rec) {
        true => size_of(&mat.texture),
        false => UNLOADED_SIZE,
    };
    let scale = if mat.natural {
        let px = (f64::from(px.0.max(1)), f64::from(px.1.max(1)));
        (m.extent.0 / px.0, m.extent.1 / px.1)
    } else {
        mat.uv_scale.unwrap_or((1.0, 1.0))
    };
    let base: Box<dyn Fn(usize, usize) -> (f64, f64)> = if let Some((a, b)) = m.flat {
        // Laid flat: the texture goes by where the point is.
        let at = fio_geometry::py::pos_of(rec);
        let (lo, uv) = (m.positions[0] + at, m.uvs[0]);
        let (g, extent) = (&g, m.extent);
        Box::new(move |r, c| {
            let p = g.at(r, c) - lo;
            (uv[0] + p[a] / extent.0, uv[1] + p[b] / extent.1)
        })
    } else {
        let u: Vec<f64> = (0..m.cols).map(|c| m.uvs[c][0]).collect();
        let v: Vec<f64> = (0..m.rows).map(|r| m.uvs[r * m.cols][1]).collect();
        let (u, v) = (controls(&u, g.width), controls(&v, g.height));
        Box::new(move |r, c| (u[c], v[r]))
    };
    let _ = write!(
        out,
        "{{\npatchDef2\n{{\n{}\n( {} {} 0 0 0 )\n(\n",
        names.of(&mat.texture, Game::Quake3),
        g.width,
        g.height
    );
    for c in 0..g.width {
        // The side that is seen is the one its columns and rows turn about:
        // of a curve turned inside out, the columns go the other way.
        let c = if m.inverted { g.width - 1 - c } else { c };
        out.push('(');
        for r in 0..g.height {
            let (bu, bv) = base(r, c);
            let [s, t] = mapview::face_uv(bu, bv, mat.uv_angle.to_radians(), scale, mat.uv_shift);
            let _ = write!(
                out,
                " ( {} {} {} )",
                point(turned(g.at(r, c))),
                finite(s),
                finite(t)
            );
        }
        out.push_str(" )\n");
    }
    out.push_str(")\n}\n}\n");
    Some(())
}

// -- lights and starts -------------------------------------------------------------

fn finite(v: f64) -> String {
    num(if v.is_finite() { v } else { 0.0 }, 9)
}

fn number(p: &Map, key: &str, default: f64) -> f64 {
    let v = p.get(key).and_then(Value::as_f64);
    v.filter(|v| v.is_finite()).unwrap_or(default).max(0.0)
}

fn numbers(p: &Map, key: &str, default: [f64; 3]) -> [f64; 3] {
    let v = p.get(key).and_then(fio_geometry::py::vec3);
    v.filter(|v| v.is_finite()).map_or(default, DVec3::to_array)
}

fn begin(out: &mut String, class: &str, pos: DVec3) {
    let _ = writeln!(
        out,
        "{{\n\"classname\" \"{class}\"\n\"origin\" \"{}\"",
        point(turned(pos))
    );
}

/// `"r g b"`, each 0 to 1 times `by`.
fn colour(p: &Map, by: f64, places: usize) -> String {
    let c = match p.get("colour") {
        Some(v) => mapview::normalize_color(Some(v)),
        None => [1.0; 3],
    };
    c.map(|v| {
        let v = f64::from(v);
        num(
            if v.is_finite() {
                v.clamp(0.0, 1.0) * by
            } else {
                by
            },
            places,
        )
    })
    .join(" ")
}

fn write_light(out: &mut String, pos: DVec3, p: &Map, game: Game, n: usize) {
    begin(out, "light", pos);
    let (bright, radius) = (
        number(p, "intensity", 1.0),
        number(p, "radius", 512.0).max(1.0),
    );
    let off = p.get("state").and_then(Value::as_str) == Some("off");
    let _ = match game {
        // It fades to nothing at `light` / `wait`: at its radius.
        Game::Quake => {
            let light = (300.0 * bright).max(1.0);
            writeln!(
                out,
                "\"light\" \"{}\"\n\"wait\" \"{}\"\n\"_color\" \"{}\"",
                num(light, 3),
                num(light / radius, 6),
                colour(p, 255.0, 0)
            )
        }
        Game::HalfLife => {
            let light = colour(p, 255.0, 0);
            writeln!(out, "\"_light\" \"{light} {}\"", num(200.0 * bright, 0))
        }
        // (By the square of the distance: 300 is one of about 512.)
        Game::Quake3 => writeln!(
            out,
            "\"light\" \"{}\"\n\"_color\" \"{}\"",
            num(radius * bright * 0.6, 3),
            colour(p, 1.0, 4)
        ),
        Game::Doom3 => {
            let r = num(radius, 3);
            writeln!(out, "\"light_radius\" \"{r} {r} {r}\"")
        }
    };
    // (Quake and Half-Life start one off only if it can be switched.)
    if off && matches!(game, Game::Quake | Game::HalfLife) {
        let _ = writeln!(out, "\"targetname\" \"light_{n}\"\n\"spawnflags\" \"1\"");
    }
    if game == Game::Doom3 {
        doom3_light(out, p, bright, off, n);
    }
    out.push_str("}\n");
}

/// What a point light and a light volume have alike in Doom 3.
fn doom3_light(out: &mut String, p: &Map, bright: f64, off: bool, n: usize) {
    let _ = writeln!(
        out,
        "\"name\" \"light_{n}\"\n\"_color\" \"{}\"",
        colour(p, bright, 4)
    );
    if !truthy(p, "casts_shadows") {
        out.push_str("\"noshadows\" \"1\"\n");
    }
    if off {
        out.push_str("\"start_off\" \"1\"\n");
    }
}

fn write_volume(out: &mut String, pos: DVec3, p: &Map, n: usize) {
    begin(out, "light", pos);
    let [x, y, z] = numbers(p, "volume_size", [256.0; 3]).map(|v| num((v.abs() * 0.5).max(1.0), 6));
    let centre = turned(DVec3::from_array(numbers(p, "source_offset", [0.0; 3])));
    let _ = writeln!(
        out,
        "\"light_radius\" \"{x} {z} {y}\"\n\"light_center\" \"{}\"",
        point(centre)
    );
    let off = p.get("state").and_then(Value::as_str) == Some("off");
    doom3_light(out, p, number(p, "intensity", 1.0), off, n);
    out.push_str("}\n");
}

fn write_start(out: &mut String, pos: DVec3, p: &Map, game: Game, first: bool) {
    // A game has one place to begin; Quake 3 begins at any of these.
    let class = match first && game != Game::Quake3 {
        true => "info_player_start",
        false => "info_player_deathmatch",
    };
    begin(out, class, pos);
    let angle = p.get("angle").and_then(Value::as_f64);
    let faces = fio_sim::session::game_angle(angle.filter(|a| a.is_finite()).unwrap_or(0.0));
    // From +Z towards +X, to from +X towards the game's +Y.
    let yaw = (faces.to_degrees() - 90.0).rem_euclid(360.0);
    let _ = writeln!(out, "\"angle\" \"{}\"\n}}", num(yaw, 3));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_names_fit_and_stay_apart() {
        let mut names = Names::default();
        let long = names.of("Rusty Corrugated Metal {old}.png", Game::HalfLife);
        assert_eq!(long, "rusty_corrugate");
        let other = names.of("rusty_corrugated_metal_new.jpg", Game::HalfLife);
        assert_eq!(other, "rusty_corruga_2");
        assert_eq!(
            names.of("Rusty Corrugated Metal {old}.png", Game::HalfLife),
            long
        );
        let mut names = Names::default();
        assert_eq!(names.of("a/Brick.png", Game::Quake3), "fio/brick");
        assert_eq!(names.of("tools/nodraw.jpg", Game::Quake3), "common/nodraw");
    }

    #[test]
    fn numbers_are_plain() {
        assert_eq!(
            [num(-0.0000001, 6), num(1.50, 6), num(-100.0, 0)],
            ["0", "1.5", "-100"]
        );
    }

    /// A curve's texture is where Fio draws it at the ends and in the middle
    /// of each section, however finely it was cut.
    #[test]
    fn curve_textures_pass_through_the_surface() {
        let along = [0.0, 0.1, 0.3, 0.6, 1.0];
        let c = controls(&along, 3);
        assert_eq!((c[0], c[2]), (0.0, 1.0));
        assert!((c[0] * 0.25 + c[1] * 0.5 + c[2] * 0.25 - 0.3).abs() < 1e-12);
    }
}
