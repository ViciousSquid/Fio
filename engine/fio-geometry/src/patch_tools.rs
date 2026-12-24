//! The curve tools (`engine/patch_tools.py`, after GtkRadiant's `pmesh.cpp`)
//! and the parts of `engine/patch_geometry.py` that make and reshape grids:
//! sections inserted and removed, the presets, shapes made from a brush,
//! caps, Thicken, Bend and the pipe bender, Transpose, Redisperse and even
//! spacing.
//!
//! Everything works on a [`Grid`] in world space and gives a new one, so
//! the caller can make it one undo step or refuse it whole. An `Err` is the
//! sentence the editor shows.

use fio_json::{Map, Value};
use fio_math::{det, DVec3};

use crate::brush::Solve;
use crate::kernel::{cross, dot};
use crate::patch::{self, make_patch, Grid, DEFAULT_TEXTURE, KEY};
use crate::patch_mesh::{is_inverted, normals_at, scale_of, surface_at};
use crate::planes::rotate_point;
use crate::py::{pval, vval};

type Res<T> = Result<T, String>;

const PI: f64 = std::f64::consts::PI;

fn v3(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

fn linspace(a: f64, b: f64, n: usize) -> impl Iterator<Item = f64> {
    let step = (b - a) / (n.max(2) - 1) as f64;
    (0..n).map(move |k| if k + 1 == n && n > 1 { b } else { a + k as f64 * step })
}

/// `numpy.interp`: `x` between the rising `xp`.
fn interp(x: f64, xp: &[f64], fp: &[f64]) -> f64 {
    let last = xp.len() - 1;
    let j = xp.partition_point(|&p| p <= x);
    if j == 0 {
        return fp[0];
    }
    if j > last {
        return fp[last];
    }
    (fp[j] - fp[j - 1]) / (xp[j] - xp[j - 1]) * (x - xp[j - 1]) + fp[j - 1]
}

fn box_of(points: &[DVec3]) -> (DVec3, DVec3) {
    points.iter().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    )
}

// --------------------------------------------------------------------------
// Sections added and removed whole
// --------------------------------------------------------------------------

/// Row section `section` split in two (de Casteljau): the surface is kept.
fn insert_section(g: &Grid, section: usize) -> Grid {
    let k = 2 * section;
    let mut rows: Vec<Vec<DVec3>> = (0..g.height).map(|r| g.row(r)).collect();
    let half = |a: &[DVec3], b: &[DVec3]| -> Vec<DVec3> {
        a.iter().zip(b).map(|(a, b)| (*a + *b) * 0.5).collect()
    };
    let q0 = half(&rows[k], &rows[k + 1]);
    let q2 = half(&rows[k + 1], &rows[k + 2]);
    let mid = half(&q0, &q2);
    rows.splice(k + 1..k + 2, [q0, mid, q2]);
    Grid::from_rows(&rows)
}

/// Row section `section` merged with the one after it: both outer ends stay
/// and the merged curve passes through the old joint.
fn remove_section(g: &Grid, section: usize) -> Grid {
    let k = 2 * section;
    let mut rows: Vec<Vec<DVec3>> = (0..g.height).map(|r| g.row(r)).collect();
    let ctrl = (0..g.width)
        .map(|c| rows[k + 2][c] * 2.0 - (rows[k][c] + rows[k + 4][c]) * 0.5)
        .collect();
    rows.splice(k + 1..k + 4, [ctrl]);
    Grid::from_rows(&rows)
}

/// `resize_grid`: one section more (`+1`) or fewer (`-1`) along the rows
/// and/or columns; `None` if the grid would leave 3..=31 points. `at` is the
/// section split (or merged with the next): `None` the last, 0 the first.
pub fn resize_grid(g: &Grid, rows: i32, cols: i32, at: Option<i64>) -> Option<Grid> {
    let step_rows = |g: &Grid, step: i32| -> Option<Grid> {
        let size = g.height as i64 + 2 * step as i64;
        if !(patch::MIN_POINTS..=patch::MAX_POINTS).contains(&size) {
            return None;
        }
        let count = (g.height as i64 - 1) / 2;
        let last = if step > 0 { count - 1 } else { count - 2 };
        let section = at.map_or(last, |a| a.clamp(0, last)) as usize;
        Some(if step > 0 { insert_section(g, section) } else { remove_section(g, section) })
    };
    let mut g = g.clone();
    if rows != 0 {
        g = step_rows(&g, rows)?;
    }
    if cols != 0 {
        g = step_rows(&g.swapped(), cols)?.swapped();
    }
    Some(g)
}

// --------------------------------------------------------------------------
// Presets
// --------------------------------------------------------------------------

/// `_arc`: `sections` quadratic spans about a circle; each span's middle
/// control point is where the tangents at its ends meet.
fn arc(radius: f64, start: f64, end: f64, sections: usize) -> Vec<[f64; 2]> {
    let step = (end - start) / sections as f64;
    let on = |r: f64, a: f64| [r * det::cos(a), r * det::sin(a)];
    let mut out = vec![on(radius, start)];
    for k in 0..sections {
        let a0 = start + k as f64 * step;
        out.push(on(radius / det::cos(step * 0.5), a0 + step * 0.5));
        out.push(on(radius, a0 + step));
    }
    out
}

fn lerp_rows(a: &[DVec3], b: &[DVec3], n: usize) -> Grid {
    let rows: Vec<Vec<DVec3>> = (0..n)
        .map(|k| {
            let t = k as f64 / (n - 1) as f64;
            a.iter().zip(b).map(|(a, b)| *a + (*b - *a) * t).collect()
        })
        .collect();
    Grid::from_rows(&rows)
}

fn raised(base: &[DVec3], height: f64) -> Grid {
    let top: Vec<_> = base.iter().map(|p| *p + v3(0.0, height, 0.0)).collect();
    lerp_rows(base, &top, 3)
}

/// The grid of a preset at its own size (`PRESETS`): `cylinder`, `arch`,
/// `curved_wall` or `dome`. All face outward (the arch into its opening).
pub fn preset_grid(preset: &str) -> Option<Grid> {
    let floor = |ring: Vec<[f64; 2]>| -> Vec<DVec3> {
        ring.iter().map(|p| v3(p[0], 0.0, p[1])).collect()
    };
    Some(match preset {
        "cylinder" => raised(&floor(arc(64.0, 0.0, -2.0 * PI, 4)), 128.0),
        "arch" => {
            let (radius, spring, depth) = (64.0, 64.0, 32.0);
            let mut profile = vec![[-radius, 0.0], [-radius, spring * 0.5], [-radius, spring]];
            profile.extend(arc(radius, PI, 0.0, 2)[1..].iter().map(|p| [p[0], p[1] + spring]));
            profile.extend([[radius, spring * 0.5], [radius, 0.0]]);
            let at = |z: f64| -> Vec<DVec3> { profile.iter().map(|p| v3(p[0], p[1], z)).collect() };
            lerp_rows(&at(-depth * 0.5), &at(depth * 0.5), 3)
        }
        "curved_wall" => {
            let mut ring = arc(128.0, 0.0, -PI * 0.5, 2);
            let n = ring.len() as f64;
            let mean = ring.iter().fold([0.0; 2], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n]);
            ring.iter_mut().for_each(|p| *p = [p[0] - mean[0], p[1] - mean[1]]);
            raised(&floor(ring), 128.0)
        }
        "dome" => {
            let ring = arc(1.0, 0.0, -2.0 * PI, 4);
            let radius = 64.0;
            let rows: Vec<Vec<DVec3>> = [(radius, 0.0), (radius, radius), (0.0, radius)]
                .iter()
                .map(|&(r, y)| ring.iter().map(|p| v3(p[0] * r, y, p[1] * r)).collect())
                .collect();
            Grid::from_rows(&rows)
        }
        _ => return None,
    })
}

fn sub_value(sub: Option<(usize, usize)>) -> Option<Value> {
    sub.map(|(a, b)| Value::Array(vec![Value::Int(a as i64), Value::Int(b as i64)]))
}

/// `make_curve(preset, base, texture, subdivisions)`: a new curve standing
/// centred on `base`.
pub fn make_curve(id: String, preset: &str, base: DVec3, texture: &str, sub: Option<(usize, usize)>) -> Res<Map> {
    let g = preset_grid(preset).ok_or_else(|| format!("no shape '{preset}'"))?;
    let (lo, hi) = g.bounds();
    let centre = (lo + hi) * 0.5;
    let at = base - v3(centre.x, lo.y, centre.z);
    let points = g.points.iter().map(|p| *p + at).collect();
    new_curve(id, &Grid { points, ..g }, None, Some(texture), &New { preset, solid: true, sub, ..New::default() })
}

/// `curve_from_brush`: a preset filling `brush`'s bounds, in its first
/// face's texture.
pub fn curve_from_brush(id: String, preset: &str, brush: &Map, texture: Option<&str>, sub: Option<(usize, usize)>) -> Res<Map> {
    let [cx, cy, cz, hx, hy, hz] = crate::placement::world_box(brush, &Solve, None);
    let own = crate::faces::face_textures(brush).into_iter().next();
    let texture = texture.map(str::to_string).or(own).unwrap_or_else(|| DEFAULT_TEXTURE.into());
    let mut c = make_curve(id, preset, v3(cx, cy - hy, cz), &texture, sub)?;
    let (o, h) = (v3(cx, cy, cz), v3(hx, hy, hz));
    if !patch::fit_to_bounds(&mut c, o - h, o + h) {
        return Err("that brush is too thin to hold a curve".into());
    }
    Ok(c)
}

// --------------------------------------------------------------------------
// Small pieces
// --------------------------------------------------------------------------

fn close(a: impl Iterator<Item = DVec3>, b: impl Iterator<Item = DVec3>) -> bool {
    a.zip(b).all(|(a, b)| (a - b).abs().max_element() <= 1e-3)
}

/// The first and last columns coincide (a tube around its rows).
pub fn closed_columns(g: &Grid) -> bool {
    close((0..g.height).map(|r| g.at(r, 0)), (0..g.height).map(|r| g.at(r, g.width - 1)))
}

pub fn closed_rows(g: &Grid) -> bool {
    close((0..g.width).map(|c| g.at(0, c)), (0..g.width).map(|c| g.at(g.height - 1, c)))
}

fn control_params(n: usize) -> Vec<(usize, f64)> {
    let sections = (n - 1) / 2;
    (0..n)
        .map(|k| {
            let s = (k / 2).min(sections - 1);
            (s, (k - 2 * s) as f64 * 0.5)
        })
        .collect()
}

/// The visible normal at each control point (`Patch_MeshNormals`).
pub fn control_normals(g: &Grid, inverted: bool) -> Vec<DVec3> {
    let (cu, cv) = (control_params(g.width), control_params(g.height));
    let (_, du, dv) = surface_at(g, &cu, &cv);
    let mut n = normals_at(g, &cu, &cv, &du, &dv);
    if inverted {
        n.iter_mut().for_each(|n| *n = -*n);
    }
    n
}

/// Which way the (uninverted) surface faces as a whole, area-weighted.
pub fn mean_facing(g: &Grid) -> DVec3 {
    let params = |n: usize| -> Vec<(usize, f64)> {
        let s = (n - 1) / 2;
        (0..s).flat_map(|k| [(k, 0.0), (k, 0.5)]).chain([(s - 1, 1.0)]).collect()
    };
    let (_, du, dv) = surface_at(g, &params(g.width), &params(g.height));
    du.iter().zip(&dv).fold(DVec3::ZERO, |a, (u, v)| a + cross(*u, *v))
}

/// The `inverted` flag that makes `g` face along `wanted`.
pub fn inverted_for(g: &Grid, wanted: DVec3) -> bool {
    dot(mean_facing(g), wanted) < 0.0
}

// --------------------------------------------------------------------------
// Shapes from a brush: Patch_BrushToMesh
// --------------------------------------------------------------------------

/// `SHAPES`: name and label, in the menu's order. All collide.
pub const SHAPES: [(&str, &str); 14] = [
    ("cylinder", "Cylinder"),
    ("dense_cylinder", "Dense Cylinder"),
    ("very_dense_cylinder", "Very Dense Cylinder"),
    ("square_cylinder", "Square Cylinder"),
    ("cone", "Cone"),
    ("sphere", "Sphere"),
    ("dome", "Dome"),
    ("endcap", "End Cap"),
    ("bevel", "Bevel"),
    ("square_endcap", "Square End Cap"),
    ("square_bevel", "Square Bevel"),
    ("arch", "Arch"),
    ("curved_wall", "Curved Wall"),
    ("mesh", "Simple Patch Mesh"),
];

pub fn shape_label(kind: &str) -> Option<&'static str> {
    SHAPES.iter().find(|s| s.0 == kind).map(|s| s.1)
}

/// Radiant's shapes in the box -1..1, already in Fio's frame: columns are
/// `(x, y)` in Radiant's plan, its `y` Fio's `-z`.
fn radiant_shape(kind: &str) -> Grid {
    let mut cols: Vec<[f64; 2]> = match kind {
        "bevel" => vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0]],
        "endcap" => vec![[-1.0, -1.0], [-1.0, 1.0], [0.0, 1.0], [1.0, 1.0], [1.0, -1.0]],
        _ => vec![
            [-1.0, 0.0],
            [-1.0, -1.0],
            [0.0, -1.0],
            [1.0, -1.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
            [-1.0, 1.0],
            [-1.0, 0.0],
        ],
    };
    match kind {
        "square_bevel" => {
            cols[2] = cols[1];
            cols[6] = cols[7];
        }
        "square_endcap" => {
            cols[4] = cols[5];
            cols[2] = cols[1];
            cols[6] = cols[7];
            cols[7] = cols[8];
        }
        "square_cylinder" => {
            cols.rotate_left(1);
            cols[8] = cols[0];
        }
        _ => {}
    }
    let rows: Vec<Vec<DVec3>> = (0..3)
        .map(|r| {
            cols.iter()
                .map(|c| {
                    let c = if kind == "cone" && r == 2 { [0.0, 0.0] } else { *c };
                    v3(c[0], r as f64, -c[1])
                })
                .collect()
        })
        .collect();
    Grid::from_rows(&rows)
}

/// `unit_shape`: a shape's control grid at any size (the caller fits it to
/// a box); `width` x `height` is the Simple Patch Mesh's grid.
pub fn unit_shape(kind: &str, width: usize, height: usize) -> Grid {
    let ring = |sections: usize| -> Vec<DVec3> {
        arc(1.0, 0.0, -2.0 * PI, sections).iter().map(|p| v3(p[0], 0.0, p[1])).collect()
    };
    match kind {
        "cylinder" => raised(&ring(4), 2.0),
        "dense_cylinder" => raised(&ring(8), 2.0),
        "very_dense_cylinder" => raised(&ring(12), 2.0),
        "sphere" => {
            let ring = ring(4);
            let rows: Vec<Vec<DVec3>> = arc(1.0, -0.5 * PI, 0.5 * PI, 2)
                .iter()
                .map(|&[r, y]| ring.iter().map(|p| v3(p.x * r, y, p.z * r)).collect())
                .collect();
            Grid::from_rows(&rows)
        }
        "mesh" => {
            // Flat and facing up.
            let xs: Vec<f64> = linspace(-1.0, 1.0, width).collect();
            let rows: Vec<Vec<DVec3>> = linspace(1.0, -1.0, height)
                .map(|z| xs.iter().map(|x| v3(*x, 0.0, z)).collect())
                .collect();
            Grid::from_rows(&rows)
        }
        _ => preset_grid(kind).unwrap_or_else(|| radiant_shape(kind)),
    }
}

/// `shape_curve`: a new curve of `kind` filling the box `lo..hi` (a Simple
/// Patch Mesh lies across its top).
pub fn shape_curve(id: String, kind: &str, lo: DVec3, hi: DVec3, texture: &str, grid: (usize, usize)) -> Res<Map> {
    if shape_label(kind).is_none() {
        return Err(format!("no shape '{kind}'"));
    }
    let flat = kind == "mesh";
    let ok = |n: usize| (3..=31).contains(&n) && n % 2 == 1;
    if flat && !(ok(grid.0) && ok(grid.1)) {
        return Err("a patch mesh is 3 to 31 points each way, odd".into());
    }
    let g = unit_shape(kind, grid.0, grid.1);
    let lo = if flat { v3(lo.x, hi.y, lo.z) } else { lo };
    let (p_lo, p_hi) = g.bounds();
    let ext = p_hi - p_lo;
    let mut scale = DVec3::ZERO;
    for i in 0..3 {
        if ext[i] > 1e-9 {
            scale[i] = (hi[i] - lo[i]) / ext[i];
        }
    }
    let points: Vec<DVec3> = g.points.iter().map(|p| (*p - p_lo).mul_elem(scale) + lo).collect();
    if !points.iter().all(|p| p.is_finite()) {
        return Err("that box is too thin to hold a curve".into());
    }
    new_curve(id, &Grid { points, ..g }, None, Some(texture), &New { preset: kind, solid: true, ..New::default() })
}

/// What a new curve is besides its grid and its material.
#[derive(Clone, Copy, Default)]
pub struct New<'a> {
    pub preset: &'a str,
    pub solid: bool,
    pub inverted: bool,
    pub cap_texture: bool,
    pub sub: Option<(usize, usize)>,
}

/// `new_curve`: a curve brush with this control grid (world space), its
/// texture, tint and subdivisions the curve `like`'s unless given.
pub fn new_curve(id: String, g: &Grid, like: Option<&Map>, texture: Option<&str>, new: &New) -> Res<Map> {
    let like_patch = like.and_then(|l| l.get(KEY)).and_then(Value::as_object);
    let sub = new.sub.or_else(|| like_patch.map(patch::subdivisions));
    let texture = match (texture, like) {
        (Some(t), _) => Value::Str(t.into()),
        (None, Some(l)) => patch::material_texture(l),
        (None, None) => Value::Str(DEFAULT_TEXTURE.into()),
    };
    let block = make_patch(g, new.preset, new.solid, sub_value(sub).as_ref(), new.inverted, new.cap_texture)
        .ok_or("a curve's grid is 3 to 31 points each way, odd")?;
    let mut b = Map::new();
    b.insert("id", Value::Str(id));
    b.insert("pos", vval(DVec3::ZERO));
    b.insert("size", vval(DVec3::ONE));
    b.insert("operation", Value::Str("add".into()));
    b.insert(KEY, Value::Object(block));
    for key in ["tint", "colour"] {
        if let Some(v) = like.and_then(|l| l.get(key)) {
            b.insert(key, v.clone());
        }
    }
    if !patch::commit(&mut b, None, Some(texture)) {
        return Err("that would make a curve with no surface".into());
    }
    Ok(b)
}

fn grid_of(brush: &Map) -> Res<Grid> {
    patch::world_grid(brush).filter(Grid::is_patch).ok_or_else(|| "that is not a curve".into())
}

// --------------------------------------------------------------------------
// Cap: Patch_CapCurrent, Cap, CapSpecial
// --------------------------------------------------------------------------

/// The caps of an open curve, as Radiant's Cap dialog has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CapKind {
    #[default]
    Bevel,
    EndCap,
    InvertedBevel,
    InvertedEndCap,
}

impl CapKind {
    pub const ALL: [(CapKind, &'static str); 4] = [
        (CapKind::Bevel, "Bevel"),
        (CapKind::EndCap, "End Cap"),
        (CapKind::InvertedBevel, "Inverted Bevel"),
        (CapKind::InvertedEndCap, "Inverted End Cap"),
    ];

    /// The control points across the curves it fits.
    pub fn width(self) -> usize {
        match self {
            CapKind::Bevel | CapKind::InvertedBevel => 3,
            _ => 5,
        }
    }
}

const BORDER3: [(usize, usize); 8] = [(0, 0), (1, 0), (2, 0), (2, 1), (2, 2), (1, 2), (0, 2), (0, 1)];
#[rustfmt::skip]
const BORDER5: [(usize, usize); 16] = [
    (0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (4, 1), (4, 2), (4, 3),
    (4, 4), (3, 4), (2, 4), (1, 4), (0, 4), (0, 3), (0, 2), (0, 1),
];

/// A flat cap over a closed ring of control points: 3x3 or 5x5 with the
/// ring as its border, or a fan to its centre.
fn ring_cap(ring: &[DVec3]) -> Grid {
    let (lo, hi) = box_of(ring);
    let centre = (lo + hi) * 0.5;
    let (walk, size): (&[(usize, usize)], usize) = match ring.len() {
        9 => (&BORDER3, 3),
        17 => (&BORDER5, 5),
        n => {
            let middle = ring.iter().map(|p| (*p + centre) * 0.5).collect();
            return Grid::from_rows(&[ring.to_vec(), middle, vec![centre; n]]);
        }
    };
    let mut points = vec![centre; size * size];
    for (k, &(col, row)) in walk.iter().enumerate() {
        points[row * size + col] = ring[k];
    }
    Grid { width: size, height: size, points }
}

/// `CapSpecial`: the cap of an open curve's end, from its control points.
fn special_cap(kind: CapKind, p: &[DVec3]) -> Grid {
    // Radiant's `ctrl[i][j]`: i across (Fio's column).
    let cols: Vec<Vec<DVec3>> = match kind {
        CapKind::InvertedBevel => vec![vec![p[0], p[1], p[2]], vec![p[1]; 3], vec![p[1]; 3]],
        CapKind::Bevel => {
            let p4 = p[0] + (p[2] - p[1]);
            vec![vec![p4; 3], vec![p4; 3], vec![p[2], p[1], p[0]]]
        }
        CapKind::EndCap => {
            let mid = (p[4] + p[0]) * 0.5;
            vec![vec![p[0], p[1], p[2]], vec![mid, p[2], p[2]], vec![p[4], p[3], p[2]]]
        }
        CapKind::InvertedEndCap => [(4, 3), (3, 3), (2, 2), (1, 1), (0, 1)]
            .iter()
            .map(|&(a, b)| vec![p[a], p[b], p[b]])
            .collect(),
    };
    Grid::from_rows(&cols).swapped()
}

/// Whether capping `brush` asks which kind of cap (no closed edge).
pub fn needs_cap_kind(brush: &Map) -> bool {
    patch::world_grid(brush).is_some_and(|g| !(closed_columns(&g) || closed_rows(&g)))
}

/// `cap`: the caps of a curve as new curves. A closed edge is capped flat;
/// with none, `kind` caps both ends of an open curve of the right width.
pub fn cap(brush: &Map, kind: Option<CapKind>, new_id: &mut dyn FnMut() -> String) -> Res<Vec<Map>> {
    let g = grid_of(brush)?;
    let (lo, hi) = g.bounds();
    let centre = (lo + hi) * 0.5;
    let mut rings = Vec::new();
    if closed_columns(&g) {
        rings.extend([g.row(0), g.row(g.height - 1)]);
    }
    if closed_rows(&g) {
        rings.extend([g.col(0), g.col(g.width - 1)]);
    }
    // A ring drawn to a point (a dome's pole) needs no cap.
    let scale = scale_of(&g);
    let mut grids: Vec<Grid> = rings
        .iter()
        .filter(|r| {
            let (lo, hi) = box_of(r);
            (hi - lo).max_element() > 1e-4 * scale
        })
        .map(|r| ring_cap(r))
        .collect();
    if !rings.is_empty() && grids.is_empty() {
        return Err("this curve is closed: there is nothing to cap".into());
    }
    if rings.is_empty() {
        let kind = kind.ok_or(
            "this curve has no closed edge: choose a cap (Bevel, End Cap, Inverted Bevel, Inverted End Cap)",
        )?;
        let need = kind.width();
        if g.width != need {
            let shape = if need == 3 { "Bevel" } else { "End Cap" };
            return Err(format!(
                "that cap fits a curve {need} points across, as a {shape} is; this one is {} across \
                 (Transpose turns a curve's rows into columns)",
                g.width
            ));
        }
        grids = vec![special_cap(kind, &g.row(0)), special_cap(kind, &g.row(g.height - 1))];
    }
    let inside = brush.get(KEY).and_then(Value::as_object).is_some_and(is_inverted);
    grids
        .iter()
        .map(|g| {
            let (lo, hi) = g.bounds();
            let out = (lo + hi) * 0.5 - centre;
            let inverted = inverted_for(g, if inside { -out } else { out });
            let new = New { preset: "cap", inverted, cap_texture: true, ..New::default() };
            new_curve(new_id(), g, Some(brush), None, &new)
        })
        .collect()
}

// --------------------------------------------------------------------------
// Thicken: Patch_Thicken
// --------------------------------------------------------------------------

/// `thicken`: a copy of the curve pushed back from its visible side by
/// `amount`, facing the other way, and with `seams` a strip closing each
/// open edge between the two.
pub fn thicken(brush: &Map, amount: f64, seams: bool, new_id: &mut dyn FnMut() -> String) -> Res<Vec<Map>> {
    if !(amount.abs() >= 1e-6) {
        return Err("thicken by more than nothing".into());
    }
    let g = grid_of(brush)?;
    let block = brush.get(KEY).and_then(Value::as_object).ok_or("that is not a curve")?;
    let inverted = is_inverted(block);
    let solid = block.get("solid").is_some_and(Value::truthy);
    let points = g.points.iter().zip(control_normals(&g, inverted)).map(|(p, n)| *p - n * amount).collect();
    let back = Grid { points, ..g };
    let new = New { preset: "thick", inverted: !inverted, solid, ..New::default() };
    let mut out = vec![new_curve(new_id(), &back, Some(brush), None, &new)?];
    if !seams {
        return Ok(out);
    }
    // Each open edge: its line, the back's, and the line beside it.
    let mut edges = Vec::new();
    if !closed_columns(&g) {
        let w = g.width;
        edges.push((g.col(0), back.col(0), g.col(1)));
        edges.push((g.col(w - 1), back.col(w - 1), g.col(w - 2)));
    }
    if !closed_rows(&g) {
        let h = g.height;
        edges.push((g.row(0), back.row(0), g.row(1)));
        edges.push((g.row(h - 1), back.row(h - 1), g.row(h - 2)));
    }
    for (a, b, beside) in edges {
        let away = a.iter().zip(&beside).fold(DVec3::ZERO, |s, (a, b)| s + (*a - *b));
        let rows: Vec<Vec<DVec3>> = a.iter().zip(&b).map(|(a, b)| vec![*a, (*a + *b) * 0.5, *b]).collect();
        let strip = Grid::from_rows(&rows);
        let new = New { preset: "seam", inverted: inverted_for(&strip, away), ..New::default() };
        out.push(new_curve(new_id(), &strip, Some(brush), None, &new)?);
    }
    Ok(out)
}

// --------------------------------------------------------------------------
// Bend: Patch_BendToggle, and the pipe bender
// --------------------------------------------------------------------------

/// Which way a line of control points runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    Rows,
    Columns,
}

/// `bend_axes`: the rows and columns Bend can turn about, rows first.
pub fn bend_axes(g: &Grid) -> Vec<(Along, usize)> {
    let odd = |n: usize| (1..n).step_by(2);
    odd(g.height).map(|i| (Along::Rows, i)).chain(odd(g.width).map(|j| (Along::Columns, j))).collect()
}

/// `bend`: the rows (or columns) on one side of line `index` turn by
/// `angle` degrees about `axis` through the control point `pivot` on it.
pub fn bend(g: &Grid, line: Along, index: usize, pivot: usize, upper: bool, angle: f64, axis: DVec3) -> Res<Grid> {
    if line == Along::Columns {
        return Ok(bend(&g.swapped(), Along::Rows, index, pivot, upper, angle, axis)?.swapped());
    }
    if index >= g.height || pivot >= g.width {
        return Err("no such row or point to bend about".into());
    }
    if axis.length() < 1e-12 {
        return Err("a rotation needs an axis".into());
    }
    let origin = g.at(index, pivot);
    let mut out = g.clone();
    let rows = if upper { index + 1..g.height } else { 0..index };
    for p in &mut out.points[rows.start * g.width..rows.end * g.width] {
        *p = rotate_point(*p, angle, axis, origin);
    }
    Ok(out)
}

/// The most of the circle one section of a wrapped pipe goes round.
const WRAP_SPAN_DEG: f64 = 45.0;
/// Samples a section when finding where along a pipe a distance falls.
const WRAP_SAMPLES: usize = 64;
/// Samples a section round a cross-section, for its middle.
const RING_SAMPLES: usize = 16;

fn unit(v: DVec3) -> Res<DVec3> {
    let n = v.length();
    if n < 1e-12 {
        return Err("a direction needs a length".into());
    }
    Ok(v / n)
}

/// A point of the piecewise-quadratic control line `at(0..=2k)` at section
/// parameter `u` (0..=k).
fn section_point(at: impl Fn(usize) -> DVec3, k: usize, u: f64) -> DVec3 {
    let u = u.clamp(0.0, k as f64);
    let s = (u.floor() as usize).min(k - 1);
    let t = u - s as f64;
    let i = 1.0 - t;
    at(2 * s) * (i * i) + at(2 * s + 1) * (2.0 * t * i) + at(2 * s + 2) * (t * t)
}

/// The cross-section of `sec` (length down the rows) at `u`.
fn section_row(sec: &Grid, u: f64) -> Vec<DVec3> {
    let k = (sec.height - 1) / 2;
    (0..sec.width).map(|c| section_point(|r| sec.at(r, c), k, u)).collect()
}

/// The middle of a cross-section: the mean of its curve sampled evenly in
/// its parameter (the seam once, when closed), so a ring's off-curve
/// controls and doubled seam do not pull it off centre.
fn ring_mean(ring: &[DVec3], closed: bool) -> DVec3 {
    let k = (ring.len() - 1) / 2;
    let m = k * RING_SAMPLES + usize::from(!closed);
    let step = k as f64 / (k * RING_SAMPLES) as f64;
    let sum = (0..m).fold(DVec3::ZERO, |a, i| a + section_point(|j| ring[j], k, i as f64 * step));
    sum / m as f64
}

/// Where a pipe-like grid lies, seen down an axis (`bend_frame`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BendFrame {
    /// `Rows` when each row is a cross-section and the pipe's length runs
    /// down the rows (a cylinder).
    pub along: Along,
    /// The spine's point at the first cross-section.
    pub start: DVec3,
    /// From the spine's start to its end, flattened into the view.
    pub dir: DVec3,
    /// `axis x dir`.
    pub side: DVec3,
    /// How far the spine runs along `dir`.
    pub length: f64,
    /// The pipe's radius, at least 1.
    pub radius: f64,
}

const INTO_VIEW: &str = "the curve points into this view: bend it in another view";

fn length_first(g: &Grid, along: Along) -> Grid {
    match along {
        Along::Rows => g.clone(),
        Along::Columns => g.swapped(),
    }
}

/// `bend_frame(points, axis, along)`.
pub fn bend_frame(g: &Grid, axis: DVec3, along: Option<Along>) -> Res<BendFrame> {
    let a = unit(axis)?;
    let along = match along {
        Some(w) => w,
        None => {
            // The way whose spine runs further end to end; a closed way is
            // never the length.
            let mut best: Option<(Along, f64)> = None;
            let (rows, cols) = (closed_rows(g), closed_columns(g));
            for (way, len_closed, cross_closed) in [(Along::Rows, rows, cols), (Along::Columns, cols, rows)] {
                if len_closed {
                    continue;
                }
                let sec = length_first(g, way);
                let n = sec.width - usize::from(cross_closed);
                let mid = |r: usize| (0..n).fold(DVec3::ZERO, |s, c| s + sec.at(r, c)) / n as f64;
                let reach = (mid(sec.height - 1) - mid(0)).length();
                if best.is_none_or(|b| reach > b.1) {
                    best = Some((way, reach));
                }
            }
            best.ok_or("the curve is closed both ways: it has no length to bend")?.0
        }
    };
    let sec = length_first(g, along);
    let closed = closed_columns(&sec);
    let start = ring_mean(&sec.row(0), closed);
    let v = ring_mean(&sec.row(sec.height - 1), closed) - start;
    let reach = v.length();
    let flat = v - a * dot(v, a);
    if reach < 1e-6 || flat.length() < reach * det::sin(10f64.to_radians()) {
        return Err(INTO_VIEW.into());
    }
    let d = flat / flat.length();
    let length = dot(v, d);
    if length < 1e-6 {
        return Err(INTO_VIEW.into());
    }
    // The radius about the pipe's own line, tilt and all: the on-curve
    // control points are on a cylinder's true circle.
    let spine = v / reach;
    let (mut sum, mut n) = (0.0, 0);
    for r in 0..sec.height {
        for c in (0..sec.width).step_by(2) {
            let rel = sec.at(r, c) - start;
            sum += (rel - spine * dot(rel, spine)).length();
            n += 1;
        }
    }
    let radius = (sum / n as f64).max(1.0);
    Ok(BendFrame { along, start, dir: d, side: cross(a, d), length, radius })
}

/// The circle a pipe wraps round (`wrap_frame`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WrapFrame {
    pub frame: BendFrame,
    /// The circle's unit normal.
    pub axis: DVec3,
    /// Where the pipe starts to wrap: square to the circle's centre.
    pub touch: DVec3,
    /// From the circle's centre to the pipe.
    pub toward: DVec3,
    /// From the circle's centre to the spine.
    pub bend_radius: f64,
    /// The circle's centre, at the spine's depth.
    pub base: DVec3,
}

/// `wrap_frame(points, axis, centre, along)`.
pub fn wrap_frame(g: &Grid, axis: DVec3, centre: DVec3, along: Option<Along>) -> Res<WrapFrame> {
    let frame = bend_frame(g, axis, along)?;
    let a = unit(axis)?;
    let d = frame.dir;
    let touch = frame.start + d * dot(centre - frame.start, d);
    let m = touch - centre;
    let m = m - a * dot(m, a) - d * dot(m, d);
    let rb = m.length();
    if rb < 1e-6 {
        return Err("the circle is on the pipe's axis".into());
    }
    let toward = m / rb;
    Ok(WrapFrame { frame, axis: a, touch, toward, bend_radius: rb, base: touch - toward * rb })
}

fn wrap_map(p: DVec3, wf: &WrapFrame, angle: f64) -> DVec3 {
    let (a, m, rb) = (wf.axis, wf.toward, wf.bend_radius);
    let d = if angle > 0.0 { wf.frame.dir } else { -wf.frame.dir };
    let big = angle.abs();
    let rel = p - wf.touch;
    let s = dot(rel, d);
    if s <= 0.0 {
        return p;
    }
    let arc = rb * big;
    let phi = s.clamp(0.0, arc) / rb;
    let r = rb + dot(rel, m);
    let on = wf.base + a * dot(rel, a) + (m * det::cos(phi) + d * det::sin(phi)) * r;
    on + (d * det::cos(big) - m * det::sin(big)) * (s - arc).max(0.0)
}

/// `wrap_bend`: a pipe wrapped `angle` degrees round the circle about `axis`
/// through `centre`, as copper tube round a tube bender's former. A positive
/// angle wraps the part beyond where the circle is square to the pipe, a
/// negative one the part before it. The cross-sections stay whole, so the
/// pipe stays round; sections are added round the arc (one for at most
/// every 45 degrees), which can be refused.
pub fn wrap_bend(g: &Grid, axis: DVec3, centre: DVec3, angle: f64, along: Option<Along>) -> Res<Grid> {
    if angle.abs() < 1e-9 {
        return Ok(g.clone());
    }
    let wf = wrap_frame(g, axis, centre, along)?;
    let along = wf.frame.along;
    let rad = angle.to_radians();
    let d = if rad > 0.0 { wf.frame.dir } else { -wf.frame.dir };
    let arc = wf.bend_radius * rad.abs();
    let sec = length_first(g, along);
    let closed = closed_columns(&sec);
    let k = (sec.height - 1) / 2;

    // How far past the touch point (along d) the spine is, through the pipe.
    let reach = |u: f64| dot(ring_mean(&section_row(&sec, u), closed) - wf.touch, d);
    let us: Vec<f64> = linspace(0.0, k as f64, k * WRAP_SAMPLES + 1).collect();
    let ss: Vec<f64> = us.iter().map(|u| reach(*u)).collect();
    let (s_first, s_last) = (ss[0], ss[ss.len() - 1]);
    let (mut mono, mut ux) = (ss, us);
    if s_last < s_first {
        mono.reverse();
        ux.reverse();
    }
    for i in 1..mono.len() {
        mono[i] = mono[i].max(mono[i - 1]);
    }
    let u_of = |s: f64| interp(s, &mono, &ux);
    let (lo, hi) = (s_first.min(s_last), s_first.max(s_last));
    let tol = 1e-3 * wf.frame.length;

    // Section ends as (s, u), first come first kept: the pipe's ends, where
    // the arc starts and stops, its divisions, then the old ends off it.
    let mut knots: Vec<(f64, f64)> = Vec::new();
    let mut add = |s: f64, u: Option<f64>| {
        if s >= lo - tol && s <= hi + tol && !knots.iter().any(|k| (s - k.0).abs() <= tol) {
            knots.push((s, u.unwrap_or_else(|| u_of(s))));
        }
    };
    add(s_first, Some(0.0));
    add(s_last, Some(k as f64));
    add(lo.max(0.0).min(hi), None);
    add(arc.max(lo).min(hi), None);
    let spans = ((rad.abs().to_degrees() / WRAP_SPAN_DEG - 1e-9).ceil() as usize).max(1);
    for i in 1..spans {
        add(arc * i as f64 / spans as f64, None);
    }
    for j in 1..k {
        let s = reach(j as f64);
        if s <= 0.0 || s >= arc {
            add(s, Some(j as f64));
        }
    }
    knots.sort_by(|a, b| a.1.total_cmp(&b.1));
    if 2 * knots.len() - 1 > patch::MAX_POINTS as usize {
        return Err("too many rows for one bend: make the circle bigger or the angle smaller".into());
    }
    let wrapped = |u: f64| -> Vec<DVec3> {
        section_row(&sec, u).into_iter().map(|p| wrap_map(p, &wf, rad)).collect()
    };
    let mut rows = vec![wrapped(knots[0].1)];
    for w in knots.windows(2) {
        let ((s0, u0), (s1, u1)) = (w[0], w[1]);
        // Each new section passes through the wrapped pipe at its middle.
        // Off the arc the wrap is a rigid move, so the middle in the
        // parameter keeps the old surface; on it, the middle along the pipe
        // keeps the turn even.
        let rigid = (s0 <= tol && s1 <= tol) || (s0 >= arc - tol && s1 >= arc - tol);
        let mid = wrapped(if rigid { 0.5 * (u0 + u1) } else { u_of(0.5 * (s0 + s1)) });
        let end = wrapped(u1);
        let start = rows.last().unwrap();
        let ctrl = (0..sec.width).map(|c| mid[c] * 2.0 - (start[c] + end[c]) * 0.5).collect();
        rows.push(ctrl);
        rows.push(end);
    }
    if closed {
        for r in &mut rows {
            r[sec.width - 1] = r[0];
        }
    }
    let out = Grid::from_rows(&rows);
    Ok(if along == Along::Rows { out } else { out.swapped() })
}

// --------------------------------------------------------------------------
// Matrix
// --------------------------------------------------------------------------

/// `transpose`: rows become columns, then the rows are reversed so the
/// curve keeps facing the same way.
pub fn transpose(g: &Grid) -> Grid {
    let t = g.swapped();
    let rows: Vec<Vec<DVec3>> = (0..t.height).rev().map(|r| t.row(r)).collect();
    Grid::from_rows(&rows)
}

/// `space_evenly`: the sections across (or down) spaced evenly along the
/// surface, its shape kept as near as quadratic sections can. The first and
/// last lines stay exactly where they are.
pub fn space_evenly(g: &Grid, which: Along) -> Grid {
    const SAMPLES: usize = 64;
    if which == Along::Rows {
        return space_evenly(&g.swapped(), Along::Columns).swapped();
    }
    let k = (g.width - 1) / 2;
    if k < 2 {
        return g.clone();
    }
    let u: Vec<f64> = linspace(0.0, k as f64, k * SAMPLES + 1).collect();
    let line = |r: usize, u: f64| section_point(|c| g.at(r, c), k, u);
    let mut length = vec![0.0; u.len()];
    for r in 0..g.height {
        let mut last = line(r, 0.0);
        for (i, len) in length.iter_mut().enumerate().skip(1) {
            let p = line(r, u[i]);
            *len += (p - last).length() / g.height as f64;
            last = p;
        }
    }
    for i in 1..length.len() {
        length[i] += length[i - 1];
    }
    let total = length[length.len() - 1];
    if total <= 1e-9 {
        return g.clone();
    }
    let mut cuts: Vec<f64> = linspace(0.0, total, 2 * k + 1).map(|s| interp(s, &length, &u)).collect();
    cuts[0] = 0.0;
    cuts[2 * k] = k as f64;
    let rows: Vec<Vec<DVec3>> = (0..g.height)
        .map(|r| {
            let mut p: Vec<DVec3> = cuts.iter().map(|u| line(r, *u)).collect();
            for c in (1..p.len()).step_by(2) {
                p[c] = p[c] * 2.0 - (p[c - 1] + p[c + 1]) * 0.5;
            }
            p[0] = g.at(r, 0);
            p[2 * k] = g.at(r, 2 * k);
            p
        })
        .collect();
    Grid::from_rows(&rows)
}

/// `redisperse`: with `between`, each section's middle row (or column) half
/// way between its ends; without, every row spaced evenly from first to last.
pub fn redisperse(g: &Grid, which: Along, between: bool) -> Grid {
    if which == Along::Columns {
        return redisperse(&g.swapped(), Along::Rows, between).swapped();
    }
    let mut out = g.clone();
    let last = g.height - 1;
    for r in 0..g.height {
        for c in 0..g.width {
            let p = &mut out.points[r * g.width + c];
            if !between {
                *p = g.at(0, c) + (g.at(last, c) - g.at(0, c)) * (r as f64 / last as f64);
            } else if r % 2 == 1 {
                *p = (g.at(r - 1, c) + g.at(r + 1, c)) * 0.5;
            }
        }
    }
    out
}

/// A pair as a stored number list (for the corner texture).
pub(crate) fn pair_value(p: (f64, f64)) -> Value {
    pval(p.0, p.1)
}
