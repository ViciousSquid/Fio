//! `quake_map::convert` checked from the outside: what it wrote is read back
//! by a strict parser of each game's `.map`, the solids are rebuilt from
//! their planes as the games' own tools do it, and set against the World's.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use fio_app::mapview::{self, brush_mesh, Vertex};
use fio_app::quake_map::{convert, file_name, summary, Counts, Game, Summary};
use fio_editor::{Command, CurveCommand, Editor};
use fio_entities::EntityContext;
use fio_geometry::patch::{self, Grid};
use fio_geometry::{brush, faces, kinds, patch_mesh};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::kind::Kind;
use fio_world::store::brush_flags as bf;
use fio_world::{ObjectRef, World};

/// How far a corner may be from Fio's own.
const NEAR: f64 = 0.1;
/// Half the size of the space solids are cut out of; no corner is that far.
const FAR: f64 = 1.0e6;

fn v3(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

/// Fio is Y up, the games Z up.
fn to_game(p: DVec3) -> DVec3 {
    v3(p.x, -p.z, p.y)
}

fn dot(a: DVec3, b: DVec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn cross(a: DVec3, b: DVec3) -> DVec3 {
    v3(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

fn close(a: DVec3, b: DVec3) -> bool {
    (a - b).length() <= NEAR
}

// ---------------------------------------------------------------------------
// Reading a .map
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Quoted(String),
}

struct Lexer {
    /// Each with the line it is on.
    tokens: Vec<(usize, Token)>,
    at: usize,
}

type Read<T> = Result<T, String>;

impl Lexer {
    fn new(text: &str) -> Read<Lexer> {
        let mut tokens = Vec::new();
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            let bad = |c: char| (c.is_control() && c != '\t') || !c.is_ascii();
            if line.contains(bad) {
                return Err(format!("line {}: not plain text: {line:?}", n + 1));
            }
            let mut rest = line.trim_start();
            while !rest.is_empty() {
                if let Some(q) = rest.strip_prefix('"') {
                    let end = q
                        .find('"')
                        .ok_or(format!("line {}: a quote left open", n + 1))?;
                    tokens.push((n + 1, Token::Quoted(q[..end].to_string())));
                    rest = &q[end + 1..];
                    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                        return Err(format!("line {}: text against a quote", n + 1));
                    }
                } else {
                    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    let word = &rest[..end];
                    if word.contains('"') || word.starts_with("//") {
                        return Err(format!("line {}: {word:?}", n + 1));
                    }
                    tokens.push((n + 1, Token::Word(word.to_string())));
                    rest = &rest[end..];
                }
                rest = rest.trim_start();
            }
        }
        Ok(Lexer { tokens, at: 0 })
    }

    fn line(&self) -> usize {
        let at = self.at.min(self.tokens.len().saturating_sub(1));
        self.tokens.get(at).map_or(0, |t| t.0)
    }

    fn done(&self) -> bool {
        self.at >= self.tokens.len()
    }

    fn peek(&self, word: &str) -> bool {
        matches!(self.tokens.get(self.at), Some((_, Token::Word(w))) if w == word)
    }

    fn next(&mut self) -> Read<Token> {
        let t = self.tokens.get(self.at).ok_or("the file ends early")?;
        self.at += 1;
        Ok(t.1.clone())
    }

    fn word(&mut self) -> Read<String> {
        let line = self.line();
        match self.next()? {
            Token::Word(w) => Ok(w),
            t => Err(format!("line {line}: a word, not {t:?}")),
        }
    }

    fn quoted(&mut self) -> Read<String> {
        let line = self.line();
        match self.next()? {
            Token::Quoted(w) => Ok(w),
            t => Err(format!("line {line}: quoted text, not {t:?}")),
        }
    }

    fn expect(&mut self, word: &str) -> Read<()> {
        let line = self.line();
        let got = self.word()?;
        if got != word {
            return Err(format!("line {line}: {word:?}, not {got:?}"));
        }
        Ok(())
    }

    /// Digits with a point at most: what every one of the tools reads.
    fn number(&mut self) -> Read<f64> {
        let line = self.line();
        let w = self.word()?;
        number(&w).map_err(|e| format!("line {line}: {e}"))
    }

    fn whole(&mut self) -> Read<i64> {
        let line = self.line();
        let w = self.word()?;
        w.parse()
            .map_err(|_| format!("line {line}: a whole number, not {w:?}"))
    }

    /// `( n n ... )`
    fn row(&mut self, n: usize) -> Read<Vec<f64>> {
        self.expect("(")?;
        let out = (0..n).map(|_| self.number()).collect::<Read<_>>()?;
        self.expect(")")?;
        Ok(out)
    }

    /// `[ x y z offset ]`
    fn axis(&mut self) -> Read<(DVec3, f64)> {
        self.expect("[")?;
        let n = (0..4).map(|_| self.number()).collect::<Read<Vec<f64>>>()?;
        self.expect("]")?;
        Ok((v3(n[0], n[1], n[2]), n[3]))
    }
}

fn number(w: &str) -> Read<f64> {
    let digits = w.strip_prefix('-').unwrap_or(w);
    let plain = digits.starts_with(|c: char| c.is_ascii_digit())
        && digits.chars().all(|c| c.is_ascii_digit() || c == '.');
    let n: Option<f64> = w.parse().ok();
    n.filter(|n| plain && n.is_finite())
        .ok_or(format!("a number, not {w:?}"))
}

/// Where a face's texture is, as the format gives it.
#[derive(Clone, Debug)]
enum Lay {
    /// Shift, rotation, scale.
    Standard([f64; 5]),
    /// Both axes with their offsets, and the scales.
    Valve([(DVec3, f64); 2], [f64; 2]),
    Matrix([[f64; 3]; 2]),
}

#[derive(Clone, Debug)]
struct Side {
    /// Outward, of unit length; inside is `n.p <= d`.
    n: DVec3,
    d: f64,
    texture: String,
    lay: Lay,
}

#[derive(Clone, Debug)]
struct Curve {
    shader: String,
    /// Outer groups, and the points in each.
    w: usize,
    h: usize,
    /// `[group * h + point]`.
    points: Vec<DVec3>,
    st: Vec<[f64; 2]>,
}

#[derive(Default, Debug)]
struct Entity {
    keys: BTreeMap<String, String>,
    brushes: Vec<Vec<Side>>,
    curves: Vec<Curve>,
}

impl Entity {
    fn numbers(&self, key: &str) -> Read<Vec<f64>> {
        let v = self
            .keys
            .get(key)
            .ok_or(format!("{key:?} is not in {:?}", self.keys))?;
        v.split(' ')
            .map(number)
            .collect::<Read<_>>()
            .map_err(|e| format!("{key:?} {v:?}: {e}"))
    }

    fn vector(&self, key: &str) -> Read<DVec3> {
        match self.numbers(key)?[..] {
            [x, y, z] => Ok(v3(x, y, z)),
            ref n => Err(format!("{key:?}: three numbers, not {n:?}")),
        }
    }
}

fn side_of_points(p: [DVec3; 3]) -> Read<(DVec3, f64)> {
    let n = cross(p[0] - p[1], p[2] - p[1]);
    let len = n.length();
    if len < 1e-6 {
        return Err(format!("three points in a line: {p:?}"));
    }
    let n = n / len;
    Ok((n, dot(n, p[1])))
}

fn read_side(l: &mut Lexer, game: Game) -> Read<Side> {
    let line = l.line();
    let side = if game == Game::Doom3 {
        let p = l.row(4)?;
        l.expect("(")?;
        let (s, t) = (l.row(3)?, l.row(3)?);
        l.expect(")")?;
        let texture = l.quoted()?;
        for _ in 0..3 {
            l.whole()?;
        }
        let n = v3(p[0], p[1], p[2]);
        if (n.length() - 1.0).abs() > 1e-4 {
            return Err(format!("line {line}: a normal of length {}", n.length()));
        }
        let lay = Lay::Matrix([[s[0], s[1], s[2]], [t[0], t[1], t[2]]]);
        Side {
            n: n / n.length(),
            d: -p[3] / n.length(),
            texture,
            lay,
        }
    } else {
        let mut p = [DVec3::ZERO; 3];
        for p in &mut p {
            let r = l.row(3)?;
            *p = v3(r[0], r[1], r[2]);
        }
        let (n, d) = side_of_points(p).map_err(|e| format!("line {line}: {e}"))?;
        let texture = l.word()?;
        let lay = if game == Game::HalfLife {
            let axes = [l.axis()?, l.axis()?];
            l.number()?;
            Lay::Valve(axes, [l.number()?, l.number()?])
        } else {
            let mut a = [0.0; 5];
            for a in &mut a {
                *a = l.number()?;
            }
            Lay::Standard(a)
        };
        if game == Game::Quake3 {
            for _ in 0..3 {
                l.whole()?;
            }
        }
        Side { n, d, texture, lay }
    };
    let scales = match &side.lay {
        Lay::Standard(a) => vec![a[3], a[4]],
        Lay::Valve(_, s) => s.to_vec(),
        // (A matrix may be flat: a picture drawn out to one line of it.)
        Lay::Matrix(_) => vec![],
    };
    if scales.contains(&0.0) {
        return Err(format!("line {line}: a texture of no scale: {side:?}"));
    }
    // One face, one line.
    if l.tokens[l.at - 1].0 != line || (!l.done() && l.line() == line) {
        return Err(format!("line {line}: not one face to the line"));
    }
    Ok(side)
}

fn read_curve(l: &mut Lexer) -> Read<Curve> {
    l.expect("{")?;
    let shader = l.word()?;
    let line = l.line();
    l.expect("(")?;
    let (w, h) = (l.whole()?, l.whole()?);
    for _ in 0..3 {
        l.expect("0")?;
    }
    l.expect(")")?;
    if [w, h].iter().any(|n| !(3..=31).contains(n) || n % 2 == 0) {
        return Err(format!("line {line}: a curve of {w} by {h}"));
    }
    let (w, h) = (w as usize, h as usize);
    let (mut points, mut st) = (Vec::new(), Vec::new());
    l.expect("(")?;
    for _ in 0..w {
        l.expect("(")?;
        for _ in 0..h {
            let p = l.row(5)?;
            points.push(v3(p[0], p[1], p[2]));
            st.push([p[3], p[4]]);
        }
        l.expect(")")?;
    }
    l.expect(")")?;
    l.expect("}")?;
    Ok(Curve {
        shader,
        w,
        h,
        points,
        st,
    })
}

fn read_map(text: &str, game: Game) -> Read<Vec<Entity>> {
    let mut l = Lexer::new(text)?;
    if game == Game::Doom3 {
        if text.lines().next() != Some("Version 2") {
            return Err("the first line is not \"Version 2\"".into());
        }
        l.at = 2;
    }
    let mut out = Vec::new();
    while !l.done() {
        l.expect("{")?;
        let mut e = Entity::default();
        while matches!(l.tokens.get(l.at), Some((_, Token::Quoted(_)))) {
            let line = l.line();
            let (k, v) = (l.quoted()?, l.quoted()?);
            if k.is_empty() || k.len() > 31 || v.len() > 1000 || k.contains(char::is_whitespace) {
                return Err(format!("line {line}: a key of {k:?} {v:?}"));
            }
            if e.keys.insert(k.clone(), v).is_some() {
                return Err(format!("line {line}: {k:?} twice"));
            }
        }
        while l.peek("{") {
            l.expect("{")?;
            let line = l.line();
            if game == Game::Quake3 && l.peek("patchDef2") {
                l.word()?;
                e.curves.push(read_curve(&mut l)?);
            } else {
                if game == Game::Doom3 {
                    l.expect("brushDef3")?;
                    l.expect("{")?;
                }
                let mut sides = Vec::new();
                while l.peek("(") {
                    sides.push(read_side(&mut l, game)?);
                }
                if game == Game::Doom3 {
                    l.expect("}")?;
                }
                if sides.len() < 4 {
                    return Err(format!("line {line}: a brush of {} faces", sides.len()));
                }
                e.brushes.push(sides);
            }
            l.expect("}")?;
        }
        l.expect("}")?;
        out.push(e);
    }
    let class = |e: &Entity| e.keys.get("classname").cloned().unwrap_or_default();
    if out.first().map(class).as_deref() != Some("worldspawn") {
        return Err("worldspawn is not first".into());
    }
    if game == Game::HalfLife && out[0].keys.get("mapversion").map(String::as_str) != Some("220") {
        return Err("worldspawn's mapversion is not 220".into());
    }
    Ok(out)
}

/// `TextureAxisFromPlane`: which way the standard format lays a texture on a
/// plane, before rotation.
fn standard_axes(n: DVec3) -> [DVec3; 2] {
    let (x, y, z) = (v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0));
    let ways = [
        (z, x, -y),
        (-z, x, -y),
        (x, y, -z),
        (-x, y, -z),
        (y, x, -z),
        (-y, x, -z),
    ];
    let mut best = (0.0, [x, -y]);
    for (way, u, v) in ways {
        let d = dot(n, way);
        if d > best.0 + 1e-4 {
            best = (d, [u, v]);
        }
    }
    best.1
}

impl Side {
    /// Where on its texture a point is, in pixels.
    fn texel(&self, p: DVec3, size: (u32, u32)) -> [f64; 2] {
        match &self.lay {
            Lay::Valve(axes, scale) => [0, 1].map(|i| dot(p, axes[i].0) / scale[i] + axes[i].1),
            Lay::Standard([xoff, yoff, turn, xs, ys]) => {
                let [u, v] = standard_axes(self.n);
                let nonzero = |a: DVec3| (0..3).find(|&i| a[i] != 0.0).unwrap();
                let (s, t) = (nonzero(u), nonzero(v));
                let (sin, cos) = turn.to_radians().sin_cos();
                let turned = |a: DVec3| {
                    let mut o = [a.x, a.y, a.z];
                    o[s] = cos * a[s] - sin * a[t];
                    o[t] = sin * a[s] + cos * a[t];
                    v3(o[0], o[1], o[2])
                };
                [dot(p, turned(u)) / xs + xoff, dot(p, turned(v)) / ys + yoff]
            }
            Lay::Matrix(m) => {
                // `ComputeAxisBase`
                let n =
                    [self.n.x, self.n.y, self.n.z].map(|c| if c.abs() < 1e-6 { 0.0 } else { c });
                let ry = -n[2].atan2((n[1] * n[1] + n[0] * n[0]).sqrt());
                // (Not told apart from -0 by the game: its zero is `0.0f`.)
                let rz = n[1].atan2(n[0]);
                let s = v3(-rz.sin(), rz.cos(), 0.0);
                let t = v3(-ry.sin() * rz.cos(), -ry.sin() * rz.sin(), -ry.cos());
                let (x, y) = (dot(p, s), dot(p, t));
                let size = [size.0 as f64, size.1 as f64];
                [0, 1].map(|i| (m[i][0] * x + m[i][1] * y + m[i][2]) * size[i])
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Solids from planes
// ---------------------------------------------------------------------------

/// What is left of each face once every other plane has cut it, `Err` for a
/// brush that is open or has a face that is no part of it.
fn rebuild(sides: &[Side]) -> Read<Vec<Vec<DVec3>>> {
    let mut out = Vec::new();
    for (i, s) in sides.iter().enumerate() {
        let up = if s.n.z.abs() > 0.7 {
            v3(1.0, 0.0, 0.0)
        } else {
            v3(0.0, 0.0, 1.0)
        };
        let u = cross(up, s.n);
        let u = u / u.length();
        let v = cross(s.n, u);
        let o = s.n * s.d;
        let mut ring: Vec<DVec3> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .iter()
            .map(|&(a, b)| o + u * (a * FAR) + v * (b * FAR))
            .collect();
        for (j, c) in sides.iter().enumerate() {
            if i == j {
                continue;
            }
            let over: Vec<f64> = ring.iter().map(|p| dot(c.n, *p) - c.d).collect();
            let mut left = Vec::with_capacity(ring.len() + 1);
            for k in 0..ring.len() {
                let m = (k + 1) % ring.len();
                if over[k] <= 1e-7 {
                    left.push(ring[k]);
                }
                if (over[k] > 1e-7 && over[m] < -1e-7) || (over[k] < -1e-7 && over[m] > 1e-7) {
                    left.push(ring[k] + (ring[m] - ring[k]) * (over[k] / (over[k] - over[m])));
                }
            }
            ring = left;
        }
        if ring.len() < 3 {
            return Err(format!("face {i} is no part of its brush: {s:?}"));
        }
        if ring.iter().any(|p| p.length() > FAR * 0.5) {
            return Err(format!("the brush is open at face {i}: {s:?}"));
        }
        out.push(ring);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Against the World
// ---------------------------------------------------------------------------

/// Pictures of several shapes, by name; a face drawn without its texture is
/// drawn as of this size.
fn size_of(name: &str) -> (u32, u32) {
    if name == faces::DEFAULT_TEXTURE || faces::is_mirror_texture(name) {
        return mapview::UNLOADED_SIZE;
    }
    let sum = name.bytes().map(u32::from).sum::<u32>() as usize;
    [(64, 128), (256, 64), (512, 320), (96, 48), (128, 128)][sum % 5]
}

/// Whether a picture's place `got` is `want`, up to whole repeats that are the
/// same for all of a surface's corners.
fn same_place(got: &[[f64; 2]], want: &[[f64; 2]], size: (u32, u32), off: f64) -> bool {
    let size = [size.0 as f64, size.1 as f64];
    let Some((g0, w0)) = got.first().zip(want.first()) else {
        return true;
    };
    let repeats = [0, 1].map(|i| ((g0[i] - w0[i]) / size[i]).round() * size[i]);
    got.iter()
        .zip(want)
        .all(|(g, w)| (0..2).all(|i| (g[i] - w[i] - repeats[i]).abs() <= off))
}

struct Faults {
    list: Vec<String>,
    /// How many texture layouts were compared.
    laid: usize,
}

/// What Fio draws of a brush: each face's normal, and its corners with where
/// on the picture they are (v down it, in repeats).
type Drawn = Vec<(DVec3, Vec<(DVec3, [f64; 2])>)>;

fn drawn_faces(rec: &Map, flags: u16) -> Drawn {
    let (mut verts, mut indices) = (Vec::<Vertex>::new(), Vec::new());
    brush_mesh(
        rec,
        flags,
        &mut verts,
        &mut indices,
        Some(&mut |n: &str| (1, size_of(n))),
    );
    let mut out: Drawn = Vec::new();
    for v in &verts {
        let v = v.map(f64::from);
        let (p, n) = (v3(v[0], v[1], v[2]), v3(v[3], v[4], v[5]));
        let corner = (p, [v[10], v[11]]);
        match out.last_mut().filter(|f| f.0 == n) {
            Some(f) => f.1.push(corner),
            None => out.push((n, vec![corner])),
        }
    }
    out
}

/// Every texture layout of one brush that the format can say exactly.
fn check_lay(
    game: Game,
    rec: &Map,
    flags: u16,
    sides: &[Side],
    laid: &mut usize,
) -> Result<(), String> {
    let drawn = drawn_faces(rec, flags);
    let shape = brush::get_shape(rec, &brush::Solve).unwrap();
    for f in shape.faces() {
        let Some((_, corners)) = drawn.iter().find(|d| (d.0 - f.normal).length() < 1e-5) else {
            continue;
        };
        let mat = if brush::brush_has_geometry(rec) {
            faces::plane_material(rec, f.record)
        } else {
            faces::box_material(rec, f.tag_str().unwrap_or(""))
        };
        let flat = [f.normal.x, f.normal.y, f.normal.z]
            .iter()
            .any(|c| c.abs() > 1.0 - 1e-9);
        // The standard format has a turn and two scales: not every slope, nor
        // a turn with unlike scales.
        if matches!(game, Game::Quake | Game::Quake3) && !(flat && mat.uv_angle == 0.0) {
            continue;
        }
        let n = to_game(f.normal);
        let side = sides
            .iter()
            .max_by(|a, b| dot(a.n, n).total_cmp(&dot(b.n, n)))
            .unwrap();
        let size = if faces::is_textured(rec) {
            size_of(&mat.texture)
        } else {
            mapview::UNLOADED_SIZE
        };
        // (The drawn corners' places are single precision: the brush's own.)
        let ring = f.indices.iter().map(|&i| shape.verts()[i as usize]);
        // (Drawn twice, if the brush names its plane twice: the first of them.)
        assert_eq!(corners.len() % ring.len(), 0);
        let corners = &corners[..ring.len()];
        let got: Vec<_> = ring.map(|p| side.texel(to_game(p), size)).collect();
        let want: Vec<_> = corners
            .iter()
            .map(|c| [c.1[0] * size.0 as f64, c.1[1] * size.1 as f64])
            .collect();
        // Fio draws no picture there to compare with (axes that are no
        // numbers); that the file has numbers is checked for all.
        if want.iter().flatten().any(|w| !w.is_finite()) {
            continue;
        }
        // One line of the picture all over the face: no scale says that.
        let spread = |i: usize| {
            let far = want.iter().map(|w| (w[i] - want[0][i]).abs());
            far.fold(0.0, f64::max)
        };
        if game != Game::Doom3 && (spread(0) < 0.01 || spread(1) < 0.01) {
            continue;
        }
        *laid += 1;
        if !same_place(&got, &want, size, 0.1) {
            return Err(format!(
                "texture {mat:?} of {size:?} on {:?} of {rec:?}\n  is {side:?}\n  at {got:?}\n  not {want:?}",
                f.normal
            ));
        }
    }
    Ok(())
}

fn never_a_solid(rec: &Map, flags: u16) -> bool {
    flags & (bf::TRIGGER | bf::WATER) != 0
        || kinds::is_water_or_fog(rec)
        || kinds::is_gravity_volume(rec)
        || faces::is_clip(rec)
        || brush::is_curve(rec)
}

/// Solid, in the world, and nothing but a brush: no reason to leave it out.
fn plain(rec: &Map, flags: u16) -> bool {
    !never_a_solid(rec, flags)
        && flags & (bf::HIDDEN | bf::DISABLED | bf::MOVER | bf::DOOR) == 0
        && !kinds::has_behaviour(rec)
        && !kinds::has_shader(rec)
        && kinds::solid_tool_kind(rec).is_none()
        && brush::get_shape(rec, &brush::Solve).is_some_and(|s| s.is_valid() && whole(&s))
}

/// Whether its faces close it (planes that leave it open have a shape, cut
/// off at the edge of all space), within what any of the games could hold.
fn whole(shape: &fio_geometry::ConvexGeometry) -> bool {
    let sides = shape.faces().map(|f| Side {
        n: f.normal,
        d: dot(f.normal, shape.verts()[f.indices[0] as usize]),
        texture: String::new(),
        lay: Lay::Matrix([[0.0; 3]; 2]),
    });
    let sides: Vec<Side> = sides.collect();
    !sides.iter().any(vast) && rebuild(&sides).is_ok()
}

/// A face further out than any game has room for.
fn vast(side: &Side) -> bool {
    side.d.abs() > FAR / 4.0
}

fn check_brushes(world: &World, game: Game, brushes: &[Vec<Side>], f: &mut Faults) {
    // The World's solids, by where their middle is.
    let cell = |p: DVec3| [p.x, p.y, p.z].map(|c| (c / 4.0).floor() as i64);
    let middle = |p: &[DVec3]| {
        let (mut lo, mut hi) = (p[0], p[0]);
        for q in p {
            (lo, hi) = (lo.min(*q), hi.max(*q));
        }
        (lo + hi) * 0.5
    };
    let store = &world.brushes;
    let mut by_cell = HashMap::<[i64; 3], Vec<usize>>::new();
    let shapes: Vec<_> = store
        .records
        .iter()
        .map(|r| brush::get_shape(r, &brush::Solve).filter(|s| s.is_valid()))
        .collect();
    let corners = |r: usize| -> Vec<DVec3> {
        let s = shapes[r].as_ref().unwrap();
        s.verts().iter().map(|p| to_game(*p)).collect()
    };
    for (r, s) in shapes.iter().enumerate() {
        if s.as_ref().is_some_and(|s| !s.verts().is_empty()) {
            by_cell
                .entry(cell(middle(&corners(r))))
                .or_default()
                .push(r);
        }
    }
    let mut taken = vec![false; store.len()];
    for sides in brushes {
        // (A size of 1e300 is held as one of 5e14: too big to be cut out
        // exactly, and of no use to anyone. That it is counted will do.)
        if sides.iter().any(vast) {
            continue;
        }
        let rings = match rebuild(sides) {
            Ok(rings) => rings,
            Err(e) => {
                f.list.push(format!("{e}\n  in {sides:?}"));
                continue;
            }
        };
        let points: Vec<DVec3> = rings.concat();
        let c = cell(middle(&points));
        let mut near: Vec<usize> = Vec::new();
        for i in 0..27 {
            let at = [c[0] + i % 3 - 1, c[1] + i / 3 % 3 - 1, c[2] + i / 9 - 1];
            near.extend(by_cell.get(&at).into_iter().flatten());
        }
        near.sort_unstable();
        let fits: Vec<usize> = near
            .iter()
            .copied()
            .filter(|&r| {
                let own = corners(r);
                !taken[r]
                    && own.iter().all(|a| points.iter().any(|b| close(*a, *b)))
                    && points.iter().all(|a| own.iter().any(|b| close(*a, *b)))
            })
            .collect();
        if fits.is_empty() {
            f.list.push(format!(
                "no brush of the World has these corners: {points:?}; near it: {:?}",
                near.iter().map(|&r| corners(r)).collect::<Vec<_>>()
            ));
            continue;
        }
        // Of several in one place, the one that is wholly as written.
        let mut why = Vec::new();
        for &r in &fits {
            let (rec, flags) = (&store.records[r], store.flags[r]);
            let mut laid = 0;
            let normals = || {
                // A plane a brush names twice is one side of the solid.
                let mut own: Vec<DVec3> = Vec::new();
                let faces = shapes[r].as_ref().unwrap().faces();
                for x in faces.filter(|x| x.indices.len() > 2) {
                    let n = to_game(x.normal);
                    if own.iter().all(|m| dot(*m, n) < 1.0 - 1e-12) {
                        own.push(n);
                    }
                }
                let got: Vec<DVec3> = sides.iter().map(|s| s.n).collect();
                let within = |a: &[DVec3], b: &[DVec3]| {
                    a.iter().all(|n| b.iter().any(|m| dot(*m, *n) > 0.999))
                };
                own.len() == got.len() && within(&own, &got) && within(&got, &own)
            };
            let fault = if never_a_solid(rec, flags) {
                Some(format!("written as a solid: {rec:?}"))
            } else if !normals() {
                Some(format!("other faces than {rec:?}: {sides:?}"))
            } else {
                check_lay(game, rec, flags, sides, &mut laid).err()
            };
            match fault {
                Some(e) => why.push((r, e)),
                None => {
                    why.clear();
                    taken[r] = true;
                    f.laid += laid;
                    break;
                }
            }
        }
        if let Some((r, e)) = why.into_iter().next() {
            taken[r] = true;
            f.list.push(e);
        }
    }
    for (r, rec) in store.records.iter().enumerate() {
        if !taken[r] && plain(rec, store.flags[r]) {
            f.list.push(format!("a solid brush is not there: {rec:?}"));
        }
    }
}

/// The control points of `c`, by group and point, at the World's row and
/// column under one of the eight ways round a grid can be written.
fn way_round(c: &Curve, way: usize, group: usize, point: usize) -> (usize, usize) {
    let g = if way & 1 != 0 { c.w - 1 - group } else { group };
    let p = if way & 2 != 0 { c.h - 1 - point } else { point };
    if way & 4 != 0 {
        (g, p)
    } else {
        (p, g)
    }
}

/// Whether a curve of these control points can be said at all.
fn sound_grid(g: &Grid) -> bool {
    g.is_patch() && g.points.iter().all(|p| p.length() < FAR)
}

/// Whether a surface has no area anywhere.
fn all_flat(at: &[DVec3], cols: usize) -> bool {
    let quads = (0..at.len() - cols).filter(|i| (i + 1) % cols != 0);
    let mut areas =
        quads.map(|i| cross(at[i + cols + 1] - at[i], at[i + cols] - at[i + 1]).length());
    areas.all(|a| a < 1e-6)
}

fn check_curve(c: &Curve, rec: &Map) -> Result<(), String> {
    let grid = patch::world_grid(rec).ok_or("no grid")?;
    let ways: Vec<usize> = (0..8)
        .filter(|&way| {
            let same_size = if way & 4 != 0 {
                (c.w, c.h) == (grid.height, grid.width)
            } else {
                (c.w, c.h) == (grid.width, grid.height)
            };
            same_size
                && (0..c.w * c.h).all(|i| {
                    let (row, col) = way_round(c, way, i / c.h, i % c.h);
                    close(c.points[i], to_game(grid.at(row, col)))
                })
        })
        .collect();
    if ways.is_empty() {
        return Err("other control points".into());
    }
    // The games draw the side that `d/dgroup x d/dpoint` points out of (a
    // front face is wound clockwise there).
    let sub = 4;
    let block = rec.get(patch::KEY).and_then(Value::as_object).unwrap();
    let own = patch_mesh::visible_normals(&grid, (sub, sub), patch_mesh::is_inverted(block));
    let own_cols = (grid.width - 1) / 2 * sub + 1;
    // As the game evaluates it: groups along u, points along v.
    let written = Grid {
        width: c.w,
        height: c.h,
        points: (0..c.h)
            .flat_map(|p| (0..c.w).map(move |g| c.points[g * c.h + p]))
            .collect(),
    };
    let (rows, cols, at) = patch::surface(&written, sub, sub);
    let sizes = Curve {
        w: cols,
        h: rows,
        shader: String::new(),
        points: Vec::new(),
        st: Vec::new(),
    };
    let faces_out = |way: usize| {
        let (mut with, mut against) = (0, 0);
        for r in 0..rows - 1 {
            for g in 0..cols - 1 {
                let p = |r: usize, g: usize| at[r * cols + g];
                let n = cross(p(r + 1, g + 1) - p(r, g), p(r + 1, g) - p(r, g + 1));
                if n.length() < 1e-6 {
                    continue;
                }
                let (row, col) = way_round(&sizes, way, g, r);
                let m = to_game(own[row * own_cols + col]);
                if m.length() < 0.5 {
                    continue;
                }
                // Next to the corner itself: well under a right angle.
                match dot(n / n.length(), m) {
                    d if d > 0.2 => with += 1,
                    d if d < -0.2 => against += 1,
                    _ => {}
                }
            }
        }
        // (One drawn to a point or a line has no sides.)
        against == 0 && (with > 0 || all_flat(&at, cols))
    };
    if !ways.iter().any(|&w| faces_out(w)) {
        return Err(format!("it shows its other side: {c:?}\n  of {rec:?}"));
    }
    // The picture, at the control points the surface goes through.
    let name = faces::face_material(rec, patch::FACE_KEY).texture;
    let drawn: Vec<_> = drawn_faces(rec, 0).into_iter().flat_map(|f| f.1).collect();
    let (su, sv) = patch::subdivisions(block);
    let mesh_cols = (grid.width - 1) / 2 * su + 1;
    if drawn.len() != mesh_cols * ((grid.height - 1) / 2 * sv + 1) {
        return Ok(());
    }
    let size = if faces::is_textured(rec) {
        size_of(&name)
    } else {
        mapview::UNLOADED_SIZE
    };
    let texel = |st: [f64; 2]| [st[0] * size.0 as f64, st[1] * size.1 as f64];
    let laid = ways.iter().any(|&way| {
        let (mut got, mut want) = (Vec::new(), Vec::new());
        for i in (0..c.w * c.h).filter(|i| (i / c.h) % 2 == 0 && (i % c.h) % 2 == 0) {
            let (row, col) = way_round(c, way, i / c.h, i % c.h);
            got.push(texel(c.st[i]));
            want.push(texel(drawn[row / 2 * sv * mesh_cols + col / 2 * su].1));
        }
        same_place(&got, &want, size, 0.1)
    });
    if !laid {
        return Err(format!("its texture lies elsewhere: {c:?}\n  of {rec:?}"));
    }
    Ok(())
}

fn check_curves(world: &World, game: Game, curves: &[Curve], f: &mut Faults) {
    if game != Game::Quake3 {
        // (The parser takes them in no other format.)
        assert!(curves.is_empty());
        return;
    }
    let store = &world.brushes;
    let mut left: Vec<usize> = (0..store.len())
        .filter(|&r| brush::is_curve(&store.records[r]))
        .collect();
    for c in curves {
        let mut why = "no curves left".to_string();
        let found = left
            .iter()
            .position(|&r| match check_curve(c, &store.records[r]) {
                Ok(()) => true,
                Err(e) => {
                    if e.len() > 25 || why.len() < 25 {
                        why = e;
                    }
                    false
                }
            });
        match found {
            Some(i) => {
                left.remove(i);
                f.laid += 1;
            }
            None => f
                .list
                .push(format!("curve {} at {:?}: {why}", c.shader, c.points[0])),
        }
    }
    for r in left {
        let rec = &store.records[r];
        let whole = patch::world_grid(rec).is_some_and(|g| sound_grid(&g));
        if whole && mapview::brush_drawn(rec, store.flags[r]) {
            f.list.push(format!("a curve is not there: {rec:?}"));
        }
    }
}

fn check_things(world: &World, game: Game, entities: &[Entity], said: &Summary, f: &mut Faults) {
    let t = &world.things;
    let rows = |k: Kind| (0..t.len()).filter(move |&r| Kind::of(&t.kind[r]) == k);
    let number = |r: usize, key: &str| t.props[r].get(key).and_then(Value::as_f64);
    let vector = |r: usize, key: &str| {
        let a = t.props[r].get(key).and_then(Value::as_array)?;
        match a.iter().map(Value::as_f64).collect::<Option<Vec<_>>>()?[..] {
            [x, y, z] => Some(v3(x, y, z)),
            _ => None,
        }
    };
    let mut lights: Vec<usize> = rows(Kind::Light).collect();
    let mut volumes: Vec<usize> = rows(Kind::LightVolume).collect();
    let (mut n_lights, mut n_volumes) = (0, 0);
    let mut starts: Vec<usize> = Vec::new();
    for e in &entities[1..] {
        let class = e.keys.get("classname").cloned().unwrap_or_default();
        let mut one = || -> Read<()> {
            if !e.brushes.is_empty() || !e.curves.is_empty() {
                return Err("brushes in it".into());
            }
            let at = e.vector("origin")?;
            let here = |r: &usize| close(to_game(t.pos[*r]), at);
            match class.as_str() {
                "light" => {
                    let light = lights.iter().position(here);
                    let volume = volumes.iter().position(here);
                    let radius = if game == Game::Doom3 {
                        let r = e.vector("light_radius")?;
                        if r.x <= 0.0 || r.y <= 0.0 || r.z <= 0.0 {
                            return Err(format!("light_radius {r:?}"));
                        }
                        Some(r)
                    } else {
                        None
                    };
                    // One of each at a place: told apart by their sizes.
                    let half = |r: usize| vector(r, "volume_size").map(|s| v3(s.x, s.z, s.y) * 0.5);
                    let fits = |want: Option<DVec3>| match (radius, want) {
                        // (What it makes of a size that is none is its own affair.)
                        (Some(a), Some(b)) if b.is_finite() && b.min_element() > 0.0 => close(a, b),
                        _ => true,
                    };
                    let sphere = |r: usize| number(r, "radius").map(|r| v3(r, r, r));
                    if let Some(i) = light.filter(|&i| fits(sphere(lights[i]))) {
                        lights.remove(i);
                        n_lights += 1;
                    } else if let Some(i) = volume.filter(|&i| fits(half(volumes[i]))) {
                        let r = volumes.remove(i);
                        n_volumes += 1;
                        let off = vector(r, "source_offset").unwrap_or(DVec3::ZERO);
                        let centre = match e.keys.contains_key("light_center") {
                            true => e.vector("light_center")?,
                            false => DVec3::ZERO,
                        };
                        if game == Game::Doom3 && !close(centre, to_game(off)) {
                            return Err(format!("light_center {centre:?}, not {off:?} (Fio)"));
                        }
                    } else {
                        return Err("no such light".into());
                    }
                }
                "info_player_start" | "info_player_deathmatch" => {
                    let r = rows(Kind::PlayerStart)
                        .find(|r| here(r) && !starts.contains(r))
                        .ok_or("no PlayerStart there")?;
                    starts.push(r);
                    let [angle] = e.numbers("angle")?[..] else {
                        return Err("an angle of several numbers".into());
                    };
                    // -1 and -2 are up and down.
                    if angle < 0.0 {
                        return Err(format!("an angle of {angle}"));
                    }
                    let a = fio_sim::session::game_angle(number(r, "angle").unwrap_or(0.0));
                    if a.abs() < 1e6 {
                        let want = to_game(v3(a.sin(), 0.0, a.cos()));
                        let (s, c) = angle.to_radians().sin_cos();
                        // (Whole degrees will do.)
                        if dot(want, v3(c, s, 0.0)) < 0.99995 {
                            return Err(format!("it looks along {angle}, not {want:?}"));
                        }
                    }
                }
                _ => return Err("a class of its own".into()),
            }
            Ok(())
        };
        if let Err(why) = one() {
            f.list.push(format!("{:?}: {why}", e.keys));
        }
    }
    let first = fio_sim::session::pick_start(world).map(|s| s.row);
    let finite = |r: usize| t.pos[r].is_finite();
    if starts.first().copied() != first && first.is_some_and(finite) {
        f.list.push(format!(
            "the start is {starts:?}, where Play's is {first:?}"
        ));
    }
    for r in lights {
        let p = &t.props[r];
        let lit = p.get("state").and_then(Value::as_str) != Some("off")
            && number(r, "intensity").is_some_and(|i| i > 0.0)
            && number(r, "radius").is_some_and(|i| i > 0.0)
            && !p.get("hidden").is_some_and(Value::truthy);
        if lit && finite(r) {
            f.list.push(format!("a light is not there: {p:?}"));
        }
    }
    let written = [
        (said.written.lights, n_lights),
        (said.written.light_volumes, n_volumes),
        (said.written.player_starts, starts.len()),
    ];
    if written.iter().any(|(a, b)| a != b) {
        f.list.push(format!(
            "lights, light volumes, starts (said, there): {written:?}"
        ));
    }
}

/// Everything that is wrong with what `convert` makes of `world`, and how
/// many texture layouts were compared.
fn faults(world: &World, game: Game) -> Faults {
    let mut f = Faults {
        list: Vec::new(),
        laid: 0,
    };
    let mut asked = |n: &str| size_of(n);
    let (text, said) = convert(world, game, &mut asked);
    if convert(world, game, &mut asked) != (text.clone(), said) {
        f.list.push("written twice, it is not the same".into());
    }
    if summary(world, game) != said {
        f.list.push(format!(
            "summary says {:?}, convert {said:?}",
            summary(world, game)
        ));
    }
    let entities = match read_map(&text, game) {
        Ok(e) => e,
        Err(e) => {
            f.list.push(e);
            return f;
        }
    };
    let (brushes, curves) = (&entities[0].brushes, &entities[0].curves);

    // Names.
    let sides = brushes.iter().flatten().map(|s| &s.texture);
    for name in sides.chain(curves.iter().map(|c| &c.shader)) {
        let bad = |c: char| c.is_whitespace() || "\"{}()[]\\;".contains(c);
        let long = matches!(game, Game::Quake | Game::HalfLife) && name.len() > 15;
        if name.is_empty() || name.len() > 63 || name.contains(bad) || long {
            f.list.push(format!("a texture called {name:?}"));
        }
    }

    // Counts.
    let of = |k: Kind| {
        world
            .things
            .kind
            .iter()
            .filter(|t| Kind::of(t) == k)
            .count()
    };
    let curves_of = |sound: bool| {
        let all = world.brushes.records.iter().filter(|r| brush::is_curve(r));
        all.filter(|r| !sound || patch::world_grid(r).is_some_and(|g| sound_grid(&g)))
            .count()
    };
    // (A curve whose block is broken may be told as either.)
    let curved =
        (said.written.curves + said.left_out.curves).clamp(curves_of(true), curves_of(false));
    let all = Counts {
        brushes: world.brushes.len() - curved,
        curves: curved,
        lights: of(Kind::Light),
        light_volumes: of(Kind::LightVolume),
        player_starts: of(Kind::PlayerStart),
    };
    let (w, l) = (said.written, said.left_out);
    let sum = Counts {
        brushes: w.brushes + l.brushes,
        curves: w.curves + l.curves,
        lights: w.lights + l.lights,
        light_volumes: w.light_volumes + l.light_volumes,
        player_starts: w.player_starts + l.player_starts,
    };
    if sum != all {
        f.list
            .push(format!("written and left out: {sum:?} of {all:?}"));
    }
    let others = world.things.len() - all.lights - all.light_volumes - all.player_starts;
    if said.others != others {
        f.list.push(format!("{} others, not {others}", said.others));
    }
    if (w.brushes, w.curves) != (brushes.len(), curves.len()) {
        f.list.push(format!(
            "said {w:?}; {} brushes and {} curves are there",
            brushes.len(),
            curves.len()
        ));
    }

    check_brushes(world, game, brushes, &mut f);
    check_curves(world, game, curves, &mut f);
    check_things(world, game, &entities, &said, &mut f);
    f
}

/// [`faults`] in every game, told together.
fn check(what: &str, world: &World) {
    let mut told = String::new();
    for game in Game::ALL {
        let f = faults(world, game);
        if !f.list.is_empty() {
            told += &format!("\n{what}, {}: {} faults", game.label(), f.list.len());
            for one in f.list.iter().take(3) {
                told += &format!("\n- {}", one.chars().take(3000).collect::<String>());
            }
        }
    }
    assert!(told.is_empty(), "{told}");
}

// ---------------------------------------------------------------------------
// Small worlds
// ---------------------------------------------------------------------------

/// A World as opening a map makes it.
fn opened(brushes: &str, things: &str) -> World {
    let doc = format!(r#"{{"version":5,"brushes":[{brushes}],"things":[{things}]}}"#);
    mapview::load_doc(&fio_json::parse(&doc).expect(&doc)).expect(&doc)
}

fn textures(names: [&str; 6]) -> String {
    let tags = ["north", "south", "east", "west", "top", "down"];
    let list: Vec<String> = tags
        .iter()
        .zip(names)
        .map(|(t, n)| format!("{t:?}:{n:?}"))
        .collect();
    format!("{{{}}}", list.join(","))
}

/// `{"n":..,"d":..}`s with `more` in each.
fn planes(list: &[(DVec3, f64)], more: impl Fn(usize) -> String) -> String {
    let list: Vec<String> = list
        .iter()
        .enumerate()
        .map(|(i, (n, d))| {
            format!(
                r#"{{"n":[{:?},{:?},{:?}],"d":{d:?}{}}}"#,
                n.x,
                n.y,
                n.z,
                more(i)
            )
        })
        .collect();
    format!(r#""geometry":{{"planes":[{}]}}"#, list.join(","))
}

fn unit(x: f64, y: f64, z: f64) -> DVec3 {
    let v = v3(x, y, z);
    v / v.length()
}

fn wedge() -> Vec<(DVec3, f64)> {
    vec![
        (v3(0.0, -1.0, 0.0), 32.0),
        (v3(-1.0, 0.0, 0.0), 64.0),
        (v3(0.0, 0.0, 1.0), 48.0),
        (v3(0.0, 0.0, -1.0), 16.0),
        (unit(1.0, 2.0, 0.0), 10.0),
    ]
}

/// Thirty planes about a point, no two alike, none along an axis.
fn many_sided() -> Vec<(DVec3, f64)> {
    (0..30)
        .map(|i| {
            let y = 1.0 - (2.0 * i as f64 + 1.0) / 30.0;
            let (s, c) = (i as f64 * 2.399963).sin_cos();
            let r = (1.0 - y * y).sqrt();
            (v3(r * c, y, r * s), 200.0 + (i % 4) as f64)
        })
        .collect()
}

#[test]
fn the_parser_reads_a_brush_as_the_tools_do() {
    // GtkRadiant's own cube, 128 across: its first face looks up.
    let text = r#"{
"classname" "worldspawn"
{
( 64 64 64 ) ( 64 -64 64 ) ( -64 64 64 ) a 0 0 0 0.5 0.5 0 0 0
( 64 64 64 ) ( -64 64 64 ) ( 64 64 -64 ) a 0 0 0 0.5 0.5 0 0 0
( 64 64 64 ) ( 64 64 -64 ) ( 64 -64 64 ) a 0 0 0 0.5 0.5 0 0 0
( -64 -64 -64 ) ( 64 -64 -64 ) ( -64 64 -64 ) a 0 0 0 0.5 0.5 0 0 0
( -64 -64 -64 ) ( -64 -64 64 ) ( 64 -64 -64 ) a 0 0 0 0.5 0.5 0 0 0
( -64 -64 -64 ) ( -64 64 -64 ) ( -64 -64 64 ) a 0 0 0 0.5 0.5 0 0 0
}
}
"#;
    let map = read_map(text, Game::Quake3).unwrap();
    let cube = &map[0].brushes[0];
    assert_eq!(cube[0].n, v3(0.0, 0.0, 1.0));
    let rings = rebuild(cube).unwrap();
    assert!(rings.iter().all(|r| r.len() == 4));
    assert!(rings
        .concat()
        .iter()
        .all(|p| (p.length() - 110.85).abs() < 0.01));
    assert!(rebuild(&cube[..5]).is_err());
    // On top the picture's rows run to -Y, and it is half as large.
    let up = cube[0].texel(v3(10.0, 20.0, 64.0), (64, 64));
    assert_eq!(up, [20.0, -40.0]);
    for bad in [
        text.replace("-64 64 64 ) a", "nan 64 64 ) a"),
        text.replace("0.5 0.5", "0.5 0"),
        text.replace(" 0 0 0\n", "\n"),
        text.replace("worldspawn\"", "worldspawn"),
        text.replacen("}\n", "", 1),
    ] {
        assert!(read_map(&bad, Game::Quake3).is_err(), "{bad}");
    }
}

#[test]
fn a_box_a_wedge_and_a_many_sided_brush() {
    let stone = textures(["stone.png"; 6]);
    let cube = format!(r#"{{"id":"a","pos":[10,20,30],"size":[64,128,32],"textures":{stone}}}"#);
    check("box", &opened(&cube, ""));
    let odd =
        format!(r#"{{"id":"a","pos":[0.5,-7.25,3.125],"size":[1,5000,0.75],"textures":{stone}}}"#);
    check("box off the grid", &opened(&odd, ""));
    check(
        "box with no textures",
        &opened(r#"{"id":"a","pos":[0,0,0],"size":[64,64,64]}"#, ""),
    );
    let shape = |list: &[(DVec3, f64)]| {
        let p = planes(list, |_| r#","texture":"stone.png""#.into());
        format!(r#"{{"id":"b","pos":[100,200,-300],"size":[64,64,64],{p}}}"#)
    };
    let w = opened(&shape(&wedge()), "");
    assert_eq!(w.brushes.len(), 1);
    check("wedge", &w);
    let w = opened(&shape(&many_sided()), "");
    let own = brush::get_shape(&w.brushes.records[0], &brush::Solve).unwrap();
    assert_eq!(own.face_count(), 30);
    check("many-sided", &w);
    check(
        "all three",
        &opened(&[cube, shape(&wedge()), odd].join(","), ""),
    );
}

/// Every way of laying a texture on every face of a box and of a wedge; what
/// was compared is counted, so that none is passed over.
#[test]
fn a_texture_scaled_shifted_and_turned_lies_as_it_is_drawn() {
    let names = ["a.png", "b.png", "c.jpg", "dir/d.png", "e.png", "f.png"];
    let tags = ["north", "south", "east", "west", "top", "down"];
    let mut n = 0;
    for scale in ["", "[1,1]", "[2,3]", "[-1.5,0.25]"] {
        for shift in ["", "[0.25,0.4]", "[-3.75,1.1]"] {
            for angle in ["", "90", "30", "-135"] {
                let each = |field: &str, v: &str| match v {
                    "" => String::new(),
                    v => {
                        let list: Vec<_> = tags.iter().map(|t| format!("{t:?}:{v}")).collect();
                        format!(r#","{field}":{{{}}}"#, list.join(","))
                    }
                };
                let natural = if scale.is_empty() { "true" } else { "" };
                let mat = [
                    each(faces::tag_dict("uv_scale"), scale),
                    each(faces::tag_dict("uv_shift"), shift),
                    each(faces::tag_dict("uv_angle"), angle),
                    each(faces::tag_dict("uv_natural"), natural),
                ]
                .concat();
                let cube = format!(
                    r#"{{"id":"a","pos":[10,20,30],"size":[64,128,32],"textures":{}{mat}}}"#,
                    textures(names)
                );
                let own = |field: &str, v: &str| match v {
                    "" => String::new(),
                    v => format!(r#","{field}":{v}"#),
                };
                let mat = [
                    own("uv_scale", scale),
                    own("uv_shift", shift),
                    own("uv_angle", angle),
                    own("uv_natural", natural),
                ]
                .concat();
                let p = planes(&wedge(), |i| {
                    format!(r#","texture":{:?}{mat}"#, names[i % names.len()])
                });
                let wedge = format!(r#"{{"id":"b","pos":[300,8,-40],{p}}}"#);
                let what = format!("scale {scale}, shift {shift}, angle {angle}");
                for (one, faces) in [(cube, 6), (wedge, 5)] {
                    let w = opened(&one, "");
                    check(&what, &w);
                    for game in [Game::HalfLife, Game::Doom3] {
                        assert_eq!(faults(&w, game).laid, faces, "{what}");
                    }
                    n += 1;
                }
            }
        }
    }
    assert_eq!(n, 96);
}

#[test]
fn a_turned_brush_keeps_its_picture() {
    let stone = textures(["stone.png", "b.png", "c.png", "d.png", "e.png", "f.png"]);
    let cube = format!(r#"{{"id":"a","pos":[10,20,30],"size":[64,128,32],"textures":{stone}}}"#);
    for (i, axis) in [v3(0.0, 1.0, 0.0), v3(1.0, 0.0, 0.0), unit(1.0, 2.0, 3.0)]
        .into_iter()
        .enumerate()
    {
        let mut w = opened(&cube, "");
        let mut rec = w.brushes.records[0].clone();
        brush::box_to_geometry(&mut rec);
        assert!(brush::rotate_brush(&mut rec, 33.0, axis, None));
        let h = w.brushes.handle(0);
        assert!(w.replace_brush_record(h, rec));
        check(&format!("turned about axis {i}"), &w);
    }
}

fn curved(kind: &str, grid: (usize, usize)) -> Map {
    let map = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../maps/Portal_Test.json"
    );
    let registry = fio_editor::default_registry(None);
    let mut ed = Editor::open(map, registry, EntityContext::deterministic()).expect("open");
    ed.apply(&Command::Select(Vec::new()));
    ed.apply(&Command::Curve(CurveCommand::Create {
        kind: kind.into(),
        grid,
        at: [128.0, 64.0, -32.0],
    }));
    let ObjectRef::Brush(h) = ed.selection[0] else {
        panic!("a curve")
    };
    ed.world.brushes.record(h).unwrap().clone()
}

#[test]
fn a_curve_is_there_in_quake_3_alone_and_shows_its_own_side() {
    let bevel = curved("bevel", (3, 3));
    let mut list = vec![
        bevel.clone(),
        curved("cylinder", (3, 3)),
        curved("arch", (3, 3)),
    ];
    // Unlike both ways, and no way round is another.
    let rows: Vec<Vec<DVec3>> = (0..3)
        .map(|r| {
            (0..7)
                .map(|c| {
                    let (r, c) = (r as f64, c as f64);
                    v3(c * 40.0, (c * 1.3).sin() * 20.0 + r * c, r * 55.0 + c)
                })
                .collect()
        })
        .collect();
    let g = Grid::from_rows(&rows);
    for g in [g.clone(), g.swapped()] {
        let mut rec = bevel.clone();
        assert!(patch::set_world_grid(&mut rec, &g));
        list.push(rec);
    }
    for rec in list.clone() {
        let mut rec = rec;
        assert!(patch::invert(&mut rec));
        let edit = faces::MaterialEdit::default().texture("wall.png");
        assert!(faces::set_face_material(&mut rec, patch::FACE_KEY, &edit));
        list.push(rec);
    }
    for (i, rec) in list.into_iter().enumerate() {
        let mut w = World::new();
        w.add_brush(rec);
        check(&format!("curve {i}"), &w);
        for game in Game::ALL {
            let mut size = |n: &str| size_of(n);
            let (text, said) = convert(&w, game, &mut size);
            let there = usize::from(game == Game::Quake3);
            assert_eq!(said.written.curves, there, "curve {i}, {}", game.label());
            assert_eq!(said.left_out.curves, 1 - there);
            assert_eq!(text.contains("patchDef2"), there == 1);
        }
    }
}

const LIGHT: &str = r#"{"type":"light","pos":[1,2,3],"properties":{"name":"L","colour":[255,128,0],"intensity":2.0,"radius":300}}"#;
const VOLUME: &str = r#"{"type":"light_volume","pos":[-10,20,40],"properties":{"name":"V","volume_size":[100,200,50],"source_offset":[5,6,7]}}"#;

fn start(pos: &str, angle: &str, more: &str) -> String {
    format!(
        r#"{{"type":"playerstart","pos":{pos},"properties":{{"name":"S","angle":{angle}{more}}}}}"#
    )
}

#[test]
fn lights_and_light_volumes() {
    let w = opened("", LIGHT);
    check("light", &w);
    for game in Game::ALL {
        assert_eq!(summary(&w, game).written.lights, 1);
    }
    let w = opened("", VOLUME);
    check("light volume", &w);
    // Doom 3's lights are boxes: there it can be said as it is.
    assert_eq!(summary(&w, Game::Doom3).written.light_volumes, 1);
    check("both", &opened("", &format!("{VOLUME},{LIGHT}")));
}

#[test]
fn a_player_starts_where_play_starts_and_looks_the_same_way() {
    for angle in ["0", "90", "37.5", "180", "-45", "270", "725"] {
        let w = opened("", &start("[64,40,-128]", angle, ""));
        check(&format!("start at {angle}"), &w);
    }
    let (a, b) = (r#","primary":false"#, r#","primary":true"#);
    let two = [start("[0,40,0]", "0", a), start("[512,40,64]", "90", b)];
    let w = opened("", &two.join(","));
    assert_eq!(fio_sim::session::pick_start(&w).unwrap().row, 1);
    check("two starts", &w);
}

#[test]
fn a_trigger_a_clip_a_volume_and_a_prop_are_left_out() {
    let stone = textures(["stone.png"; 6]);
    let good = format!(r#"{{"id":"good","pos":[0,0,0],"size":[64,64,64],"textures":{stone}}}"#);
    let water = textures(["water.png"; 6]);
    let clip = textures(["tools/clip.jpg"; 6]);
    let cases = [
        (
            "trigger",
            format!(r#""textures":{stone},"is_trigger":true"#),
        ),
        ("clip", format!(r#""textures":{clip}"#)),
        ("water", format!(r#""textures":{stone},"is_water":true"#)),
        ("water by name", format!(r#""textures":{water}"#)),
        (
            "water shader",
            format!(r#""textures":{stone},"shader":"Water""#),
        ),
        ("fog", format!(r#""textures":{stone},"shader":"Fog""#)),
        (
            "gravity",
            format!(r#""textures":{stone},"is_gravity_volume":true"#),
        ),
    ];
    let prop = r#"{"type":"prop","pos":[7,7,7],"properties":{"name":"P","model_path":"assets/models/Oil_Drum.obj"}}"#;
    for (what, keys) in cases {
        let bad = format!(r#"{{"id":"bad","pos":[500,0,0],"size":[64,64,64],{keys}}}"#);
        let w = opened(&format!("{bad},{good}"), prop);
        check(what, &w);
        for game in Game::ALL {
            let s = summary(&w, game);
            assert_eq!((s.written.brushes, s.left_out.brushes), (1, 1), "{what}");
            assert_eq!((s.written.lights, s.others), (0, 1), "{what}");
        }
    }
    check("nothing", &opened("", ""));
}

// ---------------------------------------------------------------------------
// Records no editor would make
// ---------------------------------------------------------------------------

#[test]
fn a_broken_record_spoils_nothing() {
    let stone = textures(["stone.png"; 6]);
    let good = format!(r#"{{"id":"good","pos":[9,0,0],"size":[64,64,64],"textures":{stone}}}"#);
    let nasty = r#"a \"b\" {c}\n} ( d ) \\ \u00e9 // e\u0000"#;
    let name = |n: &str| {
        let t: Vec<_> = ["north", "south", "east", "west", "top", "down"]
            .iter()
            .map(|t| format!(r#""{t}":"{n}""#))
            .collect();
        format!(
            r#""pos":[0,0,0],"size":[64,64,64],"textures":{{{}}}"#,
            t.join(",")
        )
    };
    let at = r#""pos":[0,0,0],"size":[64,64,64]"#;
    let mut open = wedge();
    open.pop();
    let mut spare = wedge();
    spare.push((v3(1.0, 0.0, 0.0), 5000.0));
    let mut twice = wedge();
    twice.push(wedge()[4]);
    let laid = |k: &str| {
        let (own, none) = (
            planes(&wedge(), |_| format!(r#","texture":"a.png",{k}"#)),
            "",
        );
        format!("{none}{at},{own}")
    };
    let brushes = [
        r#""pos":[0,0,0],"size":[NaN,64,64]"#.to_string(),
        r#""pos":[0,0,0],"size":[64,Infinity,64]"#.into(),
        r#""pos":[NaN,0,-Infinity],"size":[64,64,64]"#.into(),
        r#""pos":[0,0,0],"size":[0,0,0]"#.into(),
        r#""pos":[0,0,0],"size":[64,0,64]"#.into(),
        r#""pos":[0,0,0],"size":[64,0.001,64]"#.into(),
        r#""pos":[0,0,0],"size":[-64,64,64]"#.into(),
        r#""pos":[1e300,0,0],"size":[64,64,64]"#.into(),
        r#""pos":[0,0,0],"size":[1e300,64,64]"#.into(),
        r#""pos":[0,0,0]"#.into(),
        r#""size":[64,64,64]"#.into(),
        r#""pos":"here","size":{"x":1}"#.into(),
        r#""pos":[0,0],"size":[64]"#.into(),
        r#""pos":null,"size":null,"textures":7"#.into(),
        r#""name":"no place""#.into(),
        name(nasty),
        name(""),
        name("..."),
        name(&"long/name".repeat(40)),
        format!(r#"{at},"geometry":{{"planes":[]}}"#),
        format!(r#"{at},"geometry":{{"planes":[7,null,{{}}]}}"#),
        format!(r#"{at},"geometry":"wedge""#),
        format!("{at},{}", planes(&open, |_| String::new())),
        format!("{at},{}", planes(&spare, |_| String::new())),
        format!("{at},{}", planes(&twice, |_| String::new())),
        format!(
            "{at},{}",
            planes(&[(v3(0.0, 0.0, 0.0), 1.0); 5], |_| String::new())
        ),
        format!("{at},{}", planes(&wedge(), |_| r#","d":NaN"#.into())),
        laid(r#""uv_scale":[0,0]"#),
        laid(r#""uv_scale":[NaN,1e300]"#),
        laid(r#""uv_scale":[1e-300,1]"#),
        laid(r#""uv_shift":[Infinity,-1e300]"#),
        laid(r#""uv_angle":NaN"#),
        laid(r#""uv_u":[0,0,0],"uv_v":[0,0,0]"#),
        laid(r#""uv_u":[NaN,0,0],"uv_v":[1,0,0]"#),
        format!(r#"{at},"patch":{{}}"#),
        format!(r#"{at},"patch":7"#),
        format!(r#"{at},"patch":{{"width":3,"height":3,"points":[[0,0,0]]}}"#),
        format!(
            r#"{at},"patch":{{"width":3,"height":3,"points":[{}[0,0,NaN]]}}"#,
            "[0,0,0],".repeat(8)
        ),
        format!(
            r#"{at},"patch":{{"width":3,"height":3,"points":[{}[0,0,0]]}}"#,
            "[0,0,0],".repeat(8)
        ),
        format!(
            r#"{at},"patch":{{"width":2,"height":2,"points":[{}[0,9,0]]}}"#,
            "[0,0,0],".repeat(3)
        ),
    ];
    let things = [
        r#""type":"light","pos":[NaN,0,0],"properties":{"radius":100,"intensity":1}"#.to_string(),
        r#""type":"light","properties":{}"#.into(),
        r#""type":"light","pos":[1,2,3]"#.into(),
        r#""type":"light","pos":[1,2,3],"properties":{"radius":NaN,"intensity":Infinity,"colour":[NaN,"x"]}"#.into(),
        r#""type":"light","pos":[1,2,3],"properties":{"radius":-5,"intensity":-1,"colour":"red"}"#.into(),
        r#""type":"light","pos":[1,2,3],"properties":{"radius":1e300,"intensity":1e300,"colour":[1e300,0,0]}"#.into(),
        format!(r#""type":"light","pos":[1,2,3],"properties":{{"radius":9,"intensity":1,"name":"{nasty}"}}"#),
        r#""type":"light_volume","pos":[1,2,3],"properties":{"volume_size":[NaN,0,-1],"source_offset":7}"#.into(),
        r#""type":"light_volume","pos":[1,2,3],"properties":{"volume_size":"big"}"#.into(),
        r#""type":"playerstart","pos":[1,2,3],"properties":{"angle":NaN}"#.into(),
        r#""type":"playerstart","pos":[1,2,3],"properties":{"angle":"east","primary":3}"#.into(),
        r#""type":"playerstart","pos":[NaN,2,3],"properties":{"angle":0}"#.into(),
        r#""type":"playerstart","pos":[1,2,3]"#.into(),
        format!(r#""type":"playerstart","pos":[1,2,3],"properties":{{"angle":1e300,"name":"{nasty}"}}"#),
        format!(r#""type":"{nasty}","pos":[1,2,3],"properties":{{}}"#),
        r#""properties":{}"#.into(),
    ];
    let cases = brushes
        .iter()
        .map(|b| (b, format!(r#"{{"id":"bad",{b}}},{good}"#), String::new()))
        .chain(
            things
                .iter()
                .map(|t| (t, good.clone(), format!("{{{t}}},{LIGHT}"))),
        );
    let mut told = String::new();
    let mut n = 0;
    for (what, brushes, things) in cases {
        // Not opened as a map: a load would mend or refuse it.
        let doc = format!(r#"{{"version":5,"brushes":[{brushes}],"things":[{things}]}}"#);
        let level = fio_json::parse(&doc).unwrap_or_else(|e| panic!("{e:?}: {doc}"));
        let world = World::from_level(&level).unwrap_or_else(|e| panic!("{e:?}: {doc}"));
        let one = std::panic::AssertUnwindSafe(|| check("broken", &world));
        if let Err(e) = std::panic::catch_unwind(one) {
            let why = e.downcast_ref::<String>().cloned();
            let why = why.unwrap_or_else(|| "a panic".into());
            told += &format!("\n\n{what}{}", why.chars().take(1500).collect::<String>());
        }
        n += 1;
    }
    assert_eq!(n, brushes.len() + things.len());
    assert!(told.is_empty(), "{told}");
}

#[test]
fn a_file_is_named_after_its_map_and_its_game() {
    let map = Path::new("/maps/My Map.v2.json");
    let names: Vec<_> = Game::ALL.iter().map(|g| file_name(Some(map), *g)).collect();
    let want = [
        "_Qconverted",
        "_HLconverted",
        "_Q3converted",
        "_D3converted",
    ];
    let want: Vec<_> = want.iter().map(|e| format!("My Map.v2{e}.map")).collect();
    assert_eq!(names, want);
    assert_eq!(file_name(None, Game::Quake), "untitled_Qconverted.map");
}

// ---------------------------------------------------------------------------
// The maps that come with Fio
// ---------------------------------------------------------------------------

/// The shipped maps with brushes of every kind, the largest and those with
/// curves among them.
#[test]
fn the_shipped_maps() {
    let root = format!("{}/../../..", env!("CARGO_MANIFEST_DIR"));
    let wanted = [
        "Office_1970s",
        "Portal_Test",
        "Angled_Brush_Test",
        "_SHOWCASE",
        "conference_room",
        "MonsterTest",
        "Elevator_Test",
        "gravity_test",
        "Fog_Test",
        "Glass_Test",
        "Terrain_Test_small2",
    ];
    let mut told = String::new();
    let (mut maps, mut curves, mut laid) = (0, 0, 0);
    for path in fio_format::pack_maps::files(format!("{root}/maps").as_ref()) {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if !wanted.contains(&name.as_str()) {
            continue;
        }
        maps += 1;
        let registry = fio_editor::default_registry(Some(Path::new(&root)));
        let ed = Editor::open(&path, registry, EntityContext::deterministic()).expect(&name);
        for game in Game::ALL {
            let f = faults(&ed.world, game);
            let said = summary(&ed.world, game);
            println!("{name}, {}: {} laid, {said:?}", game.label(), f.laid);
            curves += said.written.curves;
            laid += f.laid;
            if !f.list.is_empty() {
                told += &format!("\n{name}, {}: {} faults", game.label(), f.list.len());
                for one in f.list.iter().take(3) {
                    told += &format!("\n- {}", one.chars().take(2000).collect::<String>());
                }
            }
        }
    }
    assert!(told.is_empty(), "{told}");
    assert_eq!(maps, wanted.len());
    assert!(curves >= 2 && laid > 5000, "{curves} curves, {laid} laid");
}
