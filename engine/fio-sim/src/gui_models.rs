//! GUI screens on models: a Prop whose OBJ model has a `tools/gui` material.
//!
//! Python reference: `engine/gui_models.py` (`Screen`, `is_gui_material`,
//! `model_file`, `_convex_hull`, `fit_screen`, `read_screens`, `screens`,
//! `model_path_of`, `screen_names`, `has_screen`, `face_frame`,
//! `_face_frame`) and the parts of `engine/obj_loader.py` they read (`v`,
//! `vt`, `f` fanned as `_FaceTable.triangles`, `usemtl`, `mtllib`, an MTL's
//! `newmtl` / `map_Kd` / `Ke`, the up-axis and scale tags,
//! `import_origin_offset`).
//!
//! A screen is the part of the mesh drawn with a material whose texture (or
//! name) is the GUI texture. GUI (0, 0) is texture (0, 1), GUI (1, 1) is
//! texture (1, 0); the screen must be flat. Its layout is the Prop's
//! `properties.gui_faces[material]`.
//!
//! Not ported: `.glb` models (no screens, as Python's `read_screens`
//! answers for anything but `.obj`), `shared_screen` / `dark_layout` (the
//! renderer's), and the per-frame `_FRAMES` cache (callers keep frames).

use std::collections::HashMap;

use fio_json::{Map, Value};

use crate::assets::{Assets, Stamp};
use crate::gui::{self, FaceFrame};

type V3 = [f64; 3];

/// `Screen`: one GUI material of a model, in model space.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub material: String,
    pub origin: V3,
    pub right: V3,
    pub down: V3,
    pub normal: V3,
    /// The outline of its texture coordinates, in GUI coordinates.
    pub hull: Vec<[f64; 2]>,
    pub emissive: bool,
    /// What the model's own frame leaves to be seen of it: the middle and
    /// the share of its sides of the largest rectangle, in its proportions,
    /// that nothing in front of the glass covers ([`opening`]).
    pub open: [f64; 3],
}

/// All of a screen is to be seen.
const ALL_OPEN: [f64; 3] = [0.5, 0.5, 1.0];

/// `is_gui_material(name, material)`.
pub fn is_gui_material(name: &str, texture: Option<&str>) -> bool {
    gui::is_gui_texture(texture.unwrap_or("")) || gui::is_gui_texture(name)
}

/// `model_file(model_path)`: a bare name is under `assets/models`.
pub fn model_file(model_path: &str, assets: &mut Assets) -> String {
    let path = model_path.replace('\\', "/").trim().to_string();
    if path.is_empty() {
        return path;
    }
    let bare = format!("assets/models/{path}");
    if !path.starts_with("assets/") && assets.exists(&bare) {
        return bare;
    }
    path
}

/// `_convex_hull(points)`: counter-clockwise (monotone chain), points
/// rounded to 6 places and deduplicated.
pub fn convex_hull(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let r = |x: f64| fio_geometry::py::py_round(x, 6);
    let mut unique: Vec<[f64; 2]> = points.iter().map(|p| [r(p[0]), r(p[1])]).collect();
    unique.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    unique.dedup();
    if unique.len() < 3 {
        return unique;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &p in &unique {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-12 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &p in unique.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-12 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn solve3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(a);
    let scale = a.iter().flatten().fold(0.0f64, |m, v| m.max(v.abs())).max(1e-300);
    if d.abs() <= 1e-12 * scale * scale * scale {
        return None;
    }
    let mut out = [0.0; 3];
    for k in 0..3 {
        let mut m = a;
        for row in 0..3 {
            m[row][k] = b[row];
        }
        out[k] = det(m) / d;
    }
    Some(out)
}

/// `fit_screen(material, positions, texcoords, windings)`: the affine map
/// from GUI coordinates to the model's positions (least squares), or `None`
/// when the texture coordinates span no area.
pub fn fit_screen(material: &str, positions: &[V3], texcoords: &[[f64; 2]], windings: V3) -> Option<Screen> {
    if positions.len() < 3 || positions.len() != texcoords.len() {
        return None;
    }
    let gui: Vec<[f64; 2]> = texcoords.iter().map(|t| [t[0], 1.0 - t[1]]).collect();
    let hull = convex_hull(&gui);
    if hull.len() < 3 {
        return None;
    }
    // Normal equations of [u, v, 1] @ A = p.
    let mut ata = [[0.0; 3]; 3];
    let mut atp = [[0.0; 3]; 3];
    for (g, p) in gui.iter().zip(positions) {
        let row = [g[0], g[1], 1.0];
        for i in 0..3 {
            for j in 0..3 {
                ata[i][j] += row[i] * row[j];
                atp[i][j] += row[i] * p[j];
            }
        }
    }
    let mut sol = [[0.0; 3]; 3];
    for axis in 0..3 {
        let x = solve3(ata, [atp[0][axis], atp[1][axis], atp[2][axis]])?;
        for k in 0..3 {
            sol[k][axis] = x[k];
        }
    }
    let (right, down, origin) = (sol[0], sol[1], sol[2]);
    let mut normal = windings;
    let mut length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if length < 1e-12 {
        normal = [
            down[1] * right[2] - down[2] * right[1],
            down[2] * right[0] - down[0] * right[2],
            down[0] * right[1] - down[1] * right[0],
        ];
        length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if length < 1e-12 {
            return None;
        }
    }
    Some(Screen {
        material: material.to_string(),
        origin,
        right,
        down,
        normal: normal.map(|v| v / length),
        hull,
        emissive: false,
        open: ALL_OPEN,
    })
}

/// [`Screen::open`]: `others` are the model's other triangles, looked at
/// square on. [`ALL_OPEN`] when the frame covers next to nothing, or so
/// much that it is no frame.
fn opening(screen: &Screen, others: impl Iterator<Item = [V3; 3]>) -> [f64; 3] {
    const N: usize = 200;
    let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (r2, d2) = (dot(screen.right, screen.right), dot(screen.down, screen.down));
    if r2 < 1e-18 || d2 < 1e-18 {
        return ALL_OPEN;
    }
    let near = d2.sqrt() * 1e-3;
    let far = d2.sqrt();
    let mut hidden = vec![false; N * N];
    for t in others {
        // (across, down, in front of the glass), in cells and model units.
        let p = t.map(|p| {
            let p = [p[0] - screen.origin[0], p[1] - screen.origin[1], p[2] - screen.origin[2]];
            [
                dot(p, screen.right) / r2 * N as f64,
                dot(p, screen.down) / d2 * N as f64,
                dot(p, screen.normal),
            ]
        });
        if p.iter().all(|p| p[2] <= near) || p.iter().any(|p| p[2] > far) {
            continue;
        }
        // The part of it in front of the glass.
        let mut poly: Vec<[f64; 2]> = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = (p[i], p[(i + 1) % 3]);
            if a[2] > near {
                poly.push([a[0], a[1]]);
            }
            if (a[2] > near) != (b[2] > near) {
                let k = (near - a[2]) / (b[2] - a[2]);
                poly.push([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]);
            }
        }
        let cells = |k: usize| {
            let lo = poly.iter().map(|q| q[k]).fold(f64::INFINITY, f64::min);
            let hi = poly.iter().map(|q| q[k]).fold(f64::NEG_INFINITY, f64::max);
            (lo.floor().max(0.0) as usize)..(hi.ceil().clamp(0.0, N as f64) as usize)
        };
        for y in cells(1) {
            for x in cells(0) {
                let q = [x as f64 + 0.5, y as f64 + 0.5];
                let side = |i: usize| {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])
                };
                if (0..poly.len()).all(|i| side(i) >= 0.0) || (0..poly.len()).all(|i| side(i) <= 0.0) {
                    hidden[y * N + x] = true;
                }
            }
        }
    }
    // The opening is what can be reached from the middle of the glass.
    let middle = N / 2 * N + N / 2;
    if hidden[middle] {
        return ALL_OPEN;
    }
    let mut open = vec![false; N * N];
    open[middle] = true;
    let mut todo = vec![middle];
    let (mut lo, mut hi) = ([N / 2; 2], [N / 2; 2]);
    while let Some(c) = todo.pop() {
        let at = [c % N, c / N];
        for k in 0..2 {
            lo[k] = lo[k].min(at[k]);
            hi[k] = hi[k].max(at[k]);
        }
        let next = [
            (at[0] > 0).then(|| c - 1),
            (at[0] + 1 < N).then(|| c + 1),
            (at[1] > 0).then(|| c - N),
            (at[1] + 1 < N).then(|| c + N),
        ];
        for n in next.into_iter().flatten() {
            if !hidden[n] && !open[n] {
                open[n] = true;
                todo.push(n);
            }
        }
    }
    let mid = [0, 1].map(|k| (lo[k] + hi[k] + 1) as f64 / 2.0 / N as f64);
    let fits = |share: f64| {
        let range = |k: usize| {
            let side = |by: f64| ((mid[k] + by * share / 2.0) * N as f64).clamp(0.0, N as f64);
            (side(-1.0).floor() as usize)..(side(1.0).ceil() as usize)
        };
        range(1).all(|y| range(0).all(|x| open[y * N + x]))
    };
    let share = (0..=100).rev().map(|s| s as f64 / 100.0).find(|s| fits(*s)).unwrap_or(0.0);
    if !(0.4..0.98).contains(&share) {
        return ALL_OPEN;
    }
    // A little glass between the text and the frame.
    [mid[0], mid[1], share - 0.02]
}

/// An MTL library's `(texture, emissive)` by material.
fn read_mtl(text: &str) -> HashMap<String, (Option<String>, bool)> {
    let mut out: HashMap<String, (Option<String>, bool)> = HashMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let Some(&kw) = parts.first() else { continue };
        match kw {
            "newmtl" if parts.len() > 1 => {
                let name = parts[1..].join(" ");
                out.entry(name.clone()).or_default();
                current = Some(name);
            }
            "map_Kd" | "map_Ka" if parts.len() > 1 => {
                // `_parse_texture_map`: the last token (options come first).
                if let Some(c) = &current {
                    out.entry(c.clone()).or_default().0 = Some(parts[parts.len() - 1].to_string());
                }
            }
            "Ke" if parts.len() >= 4 => {
                if let Some(c) = &current {
                    let lit = parts[1..4].iter().any(|v| v.parse::<f64>().is_ok_and(|f| f > 0.0));
                    out.entry(c.clone()).or_default().1 = lit;
                }
            }
            _ => {}
        }
    }
    out
}

/// `resolve(index, count)`: a 1-based or negative OBJ index, 0-based.
fn obj_index(text: &str, count: usize) -> Option<usize> {
    let i: i64 = text.parse().ok()?;
    let r = if i < 0 { count as i64 + i } else { i - 1 };
    (0 <= r && (r as usize) < count).then_some(r as usize)
}

/// `read_screens(path)` over an OBJ's text: `[Screen]` in material order.
/// `mtl` reads the material library the model names.
pub fn read_screens_text(text: &str, mut mtl: impl FnMut(&str) -> Option<String>) -> Vec<Screen> {
    let mut vertices: Vec<V3> = Vec::new();
    let mut texcoords: Vec<[f64; 2]> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    // Per triangle: material index, (v, vt) corners.
    let mut tris: Vec<(usize, [(Option<usize>, Option<usize>); 3])> = Vec::new();
    let mut current = String::new();
    let mut material_id: Option<usize> = None;
    let mut library: Option<String> = None;
    let (mut up_tag, mut scale) = (None, None);
    for line in text.lines() {
        let body = line.trim_start_matches([' ', '\t']);
        if body.starts_with('#') {
            let c = body.trim();
            up_tag = crate::obj_bounds::up_axis_tag(c).or(up_tag);
            scale = crate::obj_bounds::scale_tag(c).or(scale);
            continue;
        }
        let parts: Vec<&str> = body.split_whitespace().collect();
        let Some(&kw) = parts.first() else { continue };
        match kw {
            "v" if parts.len() >= 4 => {
                let p = [parts[1], parts[2], parts[3]].map(|s| s.parse::<f64>());
                vertices.push(match p {
                    [Ok(x), Ok(y), Ok(z)] => [x, y, z],
                    _ => [0.0; 3],
                });
            }
            "vt" if parts.len() >= 3 => {
                texcoords.push(match (parts[1].parse::<f64>(), parts[2].parse::<f64>()) {
                    (Ok(u), Ok(v)) => [u, v],
                    _ => [0.0; 2],
                });
            }
            "f" if parts.len() >= 4 => {
                let (nv, nt) = (vertices.len(), texcoords.len());
                let corners: Vec<(Option<usize>, Option<usize>)> = parts[1..]
                    .iter()
                    .map(|fp| {
                        let mut it = fp.split('/');
                        let v = it.next().and_then(|s| obj_index(s, nv));
                        let t = it.next().and_then(|s| obj_index(s, nt));
                        (v, t)
                    })
                    .collect();
                let id = *material_id.get_or_insert_with(|| match names.iter().position(|n| *n == current) {
                    Some(i) => i,
                    None => {
                        names.push(current.clone());
                        names.len() - 1
                    }
                });
                for k in 1..corners.len() - 1 {
                    tris.push((id, [corners[0], corners[k], corners[k + 1]]));
                }
            }
            "usemtl" if parts.len() > 1 => {
                current = parts[1..].join(" ");
                material_id = None;
            }
            "mtllib" if parts.len() > 1 => library = Some(parts[1..].join(" ")),
            _ => {}
        }
    }
    let materials = library.and_then(|l| mtl(&l)).map(|t| read_mtl(&t)).unwrap_or_default();
    let wanted: Vec<usize> = (0..names.len())
        .filter(|&i| is_gui_material(&names[i], materials.get(&names[i]).and_then(|m| m.0.as_deref())))
        .collect();
    if wanted.is_empty() || vertices.is_empty() || texcoords.is_empty() {
        return Vec::new();
    }
    // `detect_up_axis` and the scale tag, then `import_origin_offset` in
    // float32 as the loader's vertices are.
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let z_up = match up_tag {
        Some(t) => t == 'z',
        None => {
            let (y_min, y_size, z_min, z_size) = (lo[1], hi[1] - lo[1], lo[2], hi[2] - lo[2]);
            z_size > 0.0
                && y_size > 0.0
                && z_min.abs() <= 0.01 * z_size
                && !(y_min.abs() <= 0.01 * y_size)
                && y_min < -0.01 * y_size
                && z_size >= 0.5 * y_size
        }
    };
    let s = scale.filter(|s| *s != 1.0).unwrap_or(1.0);
    let vertices: Vec<V3> = vertices
        .iter()
        .map(|v| {
            let v = if z_up { [v[0], v[2], -v[1]] } else { *v };
            v.map(|c| c * s)
        })
        .collect();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k] as f32);
            hi[k] = hi[k].max(v[k] as f32);
        }
    }
    let mut offset = [0.0f64; 3];
    for k in 0..3 {
        let centre = (lo[k] + hi[k]) * 0.5;
        let threshold = ((hi[k] - lo[k]) * 0.5 * 4.0).max(2.0);
        if centre.abs() > threshold {
            offset[k] = centre as f64;
        }
    }
    let vertices: Vec<V3> = vertices
        .iter()
        .map(|v| [v[0] - offset[0], v[1] - offset[1], v[2] - offset[2]])
        .collect();
    let mut out = Vec::new();
    'material: for index in wanted {
        let mut points = Vec::new();
        let mut uvs = Vec::new();
        let mut windings = [0.0; 3];
        for (id, corners) in &tris {
            if *id != index {
                continue;
            }
            let mut p = [[0.0; 3]; 3];
            for (k, (v, t)) in corners.iter().enumerate() {
                let (Some(v), Some(t)) = (v, t) else {
                    continue 'material;
                };
                p[k] = vertices[*v];
                points.push(vertices[*v]);
                uvs.push(texcoords[*t]);
            }
            let a = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
            let b = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
            windings[0] += a[1] * b[2] - a[2] * b[1];
            windings[1] += a[2] * b[0] - a[0] * b[2];
            windings[2] += a[0] * b[1] - a[1] * b[0];
        }
        if points.is_empty() {
            continue;
        }
        if let Some(mut screen) = fit_screen(&names[index], &points, &uvs, windings) {
            screen.emissive = materials.get(&names[index]).is_some_and(|m| m.1);
            let others = tris.iter().filter(|(id, _)| *id != index);
            screen.open = opening(
                &screen,
                others.filter_map(|(_, c)| Some([vertices[c[0].0?], vertices[c[1].0?], vertices[c[2].0?]])),
            );
            out.push(screen);
        }
    }
    out
}

/// What [`read_screens_text`] answers, from the file's bytes: a model none
/// of whose materials is a screen (nearly all of them) is told by its few
/// `usemtl` and `mtllib` lines (`may_have_screens`), its numbers unread.
fn read_screens(data: &[u8], mut library: impl FnMut(&str) -> Option<String>) -> Vec<Screen> {
    let mut names: Vec<String> = Vec::new();
    let mut lib = None;
    let mut last: &[u8] = b"";
    for line in data.split(|b| *b == b'\n') {
        // `u` and `m` begin none of the lines that make up a model's bulk.
        if !matches!(line.first(), Some(b'u' | b'm' | b' ' | b'\t')) || line == last {
            continue;
        }
        last = line;
        let line = String::from_utf8_lossy(line);
        let mut parts = line.split_whitespace();
        let word = parts.next();
        let rest = || parts.collect::<Vec<_>>().join(" ");
        match word {
            Some("usemtl") => names.push(rest()),
            Some("mtllib") => lib = Some(rest()).filter(|l| !l.is_empty()).or(lib),
            _ => {}
        }
    }
    let text = lib.and_then(|l| library(&l));
    let materials = text.as_deref().map(read_mtl).unwrap_or_default();
    if !names
        .iter()
        .any(|n| is_gui_material(n, materials.get(n).and_then(|m| m.0.as_deref())))
    {
        return Vec::new();
    }
    read_screens_text(&String::from_utf8_lossy(data), |_| text.clone())
}

type Screens = std::sync::Arc<Vec<Screen>>;
/// A model's screens by its file, with the material library they were read
/// with: read once for the whole process, for the editor's view and Play.
type Known = HashMap<Stamp, (Option<(String, Option<Stamp>)>, Screens)>;

fn known() -> std::sync::MutexGuard<'static, Known> {
    static KNOWN: std::sync::OnceLock<std::sync::Mutex<Known>> = std::sync::OnceLock::new();
    KNOWN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The file `model_path` names, when it is one that can have screens and is
/// there.
fn screen_file(assets: &mut Assets, model_path: &str) -> Option<(String, Stamp)> {
    let path = model_file(model_path, assets);
    let stamp = path.to_lowercase().ends_with(".obj").then(|| assets.stamp(&path))??;
    Some((path, stamp))
}

fn recall(assets: &mut Assets, stamp: &Stamp) -> Option<Screens> {
    let (library, found) = known().get(stamp).cloned()?;
    library.is_none_or(|(path, was)| assets.stamp(&path) == was).then_some(found)
}

/// Read the model at `path`, `data` its bytes, and remember it.
fn learn(assets: &mut Assets, path: &str, stamp: Stamp, data: &[u8]) -> Screens {
    let dir = path.rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
    let mut library = None;
    let found = std::sync::Arc::new(read_screens(data, |lib| {
        let lib = format!("{dir}{lib}");
        let text = assets.bytes(&lib).map(|b| String::from_utf8_lossy(&b).into_owned());
        let stamp = assets.stamp(&lib);
        library = Some((lib, stamp));
        text
    }));
    known().insert(stamp, (library, found.clone()));
    found
}

/// Read the screens of all of `models` that are not known yet, on every
/// core: called while a map loads, off the main thread, so that neither the
/// view nor Play's start reads the models one by one.
pub fn warm(root: &std::path::Path, models: impl IntoIterator<Item = String>) {
    let mut assets = Assets::new(root).holding();
    let models: std::collections::BTreeSet<String> = models.into_iter().filter(|m| !m.is_empty()).collect();
    let files: std::collections::BTreeMap<String, Stamp> = models.iter().filter_map(|m| screen_file(&mut assets, m)).collect();
    let files: Vec<_> = files
        .into_iter()
        .filter(|(_, stamp)| recall(&mut assets, stamp).is_none())
        .collect();
    // A few at a time: their bytes are held only while they are read.
    for batch in files.chunks(16) {
        let read: Vec<_> = batch
            .iter()
            .filter_map(|(path, stamp)| Some((path, stamp, assets.bytes_deferred(path)?)))
            .collect();
        fio_par::map_owned(read, 2, |(path, stamp, data)| {
            if let Some(data) = data.finish() {
                learn(&mut Assets::new(root), path, stamp.clone(), &data);
            }
        });
    }
}

/// `screens(model_path)`, looked up once per path for the session.
#[derive(Default)]
pub struct ModelScreens {
    cache: HashMap<String, Screens>,
}

impl ModelScreens {
    /// The screens of the model `model_path` (empty for none, a `.glb`, or
    /// one that does not read).
    pub fn get(&mut self, assets: &mut Assets, model_path: &str) -> Screens {
        if let Some(found) = self.cache.get(model_path) {
            return found.clone();
        }
        let found = match screen_file(assets, model_path) {
            Some((path, stamp)) => match recall(assets, &stamp) {
                Some(found) => found,
                None => assets
                    .bytes(&path)
                    .map(|data| learn(assets, &path, stamp, &data))
                    .unwrap_or_default(),
            },
            None => Default::default(),
        };
        self.cache.insert(model_path.to_string(), found.clone());
        found
    }
}

/// `model_path_of(thing)`: '' for a sprite.
pub fn model_path_of(props: &Map) -> String {
    let mode = match props.get("render_mode") {
        Some(v) if v.truthy() => fio_geometry::py::py_str(v).to_lowercase(),
        _ => "model".into(),
    };
    if mode == "billboard" {
        return String::new();
    }
    match props.get("model_path") {
        Some(v) if v.truthy() => fio_geometry::py::py_str(v),
        _ => String::new(),
    }
}

/// `_turn(s, t)`, `_unturn(u, v)`.
fn turn(s: f64, t: f64) -> (f64, f64) {
    (1.0 - t, s)
}
fn unturn(u: f64, v: f64) -> (f64, f64) {
    (v, 1.0 - u)
}

/// `_face_frame(thing, screen, layout)`: the screen where the Prop is now.
/// `basis` is the model matrix's 3x3 (columns, `_model_transform_columns`),
/// `pos` the Prop's position.
pub fn screen_frame(screen: &Screen, basis: [[f64; 3]; 3], pos: V3, layout: Option<&Map>) -> Option<FaceFrame> {
    // basis[c] is column c.
    let apply = |p: V3| {
        [
            basis[0][0] * p[0] + basis[1][0] * p[1] + basis[2][0] * p[2],
            basis[0][1] * p[0] + basis[1][1] * p[1] + basis[2][1] * p[2],
            basis[0][2] * p[0] + basis[1][2] * p[1] + basis[2][2] * p[2],
        ]
    };
    let at = |s: f64, t: f64| {
        let m = [
            screen.origin[0] + screen.right[0] * s + screen.down[0] * t,
            screen.origin[1] + screen.right[1] * s + screen.down[1] * t,
            screen.origin[2] + screen.right[2] * s + screen.down[2] * t,
        ];
        let w = apply(m);
        [w[0] + pos[0], w[1] + pos[1], w[2] + pos[2]]
    };
    let turns = gui::turns_of(layout);
    let old_of = |mut u: f64, mut v: f64| {
        for _ in 0..turns {
            (u, v) = turn(u, v);
        }
        (u, v)
    };
    let (a, b) = old_of(0.0, 0.0);
    let origin = at(a, b);
    let (a, b) = old_of(1.0, 0.0);
    let r = at(a, b);
    let (a, b) = old_of(0.0, 1.0);
    let d = at(a, b);
    let mut origin = origin;
    let mut right = [r[0] - origin[0], r[1] - origin[1], r[2] - origin[2]];
    let mut down = [d[0] - origin[0], d[1] - origin[1], d[2] - origin[2]];
    let len = |v: V3| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len(right) < 1e-9 || len(down) < 1e-9 {
        return None;
    }
    // The normal goes by the inverse transpose.
    let m = [
        [basis[0][0], basis[1][0], basis[2][0]],
        [basis[0][1], basis[1][1], basis[2][1]],
        [basis[0][2], basis[1][2], basis[2][2]],
    ];
    let cof = |r0: usize, c0: usize| {
        let rows: Vec<usize> = (0..3).filter(|r| *r != r0).collect();
        let cols: Vec<usize> = (0..3).filter(|c| *c != c0).collect();
        let v = m[rows[0]][cols[0]] * m[rows[1]][cols[1]] - m[rows[0]][cols[1]] * m[rows[1]][cols[0]];
        if (r0 + c0) % 2 == 0 {
            v
        } else {
            -v
        }
    };
    let det = m[0][0] * cof(0, 0) + m[0][1] * cof(0, 1) + m[0][2] * cof(0, 2);
    if det.abs() < 1e-300 {
        return None;
    }
    // inv(M).T = cofactor(M) / det.
    let n = screen.normal;
    let mut normal = [0.0; 3];
    for i in 0..3 {
        normal[i] = (cof(i, 0) * n[0] + cof(i, 1) * n[1] + cof(i, 2) * n[2]) / det;
    }
    let l = len(normal);
    if l < 1e-12 {
        return None;
    }
    let normal = normal.map(|v| v / l);
    let mut uv: Vec<[f64; 2]> = screen
        .hull
        .iter()
        .map(|&[s, t]| {
            let (mut u, mut v) = (s, t);
            for _ in 0..turns {
                (u, v) = unturn(u, v);
            }
            [u, v]
        })
        .collect();
    let polygon = uv
        .iter()
        .map(|[u, v]| {
            [
                origin[0] + right[0] * u + down[0] * v,
                origin[1] + right[1] * u + down[1] * v,
                origin[2] + right[2] * u + down[2] * v,
            ]
        })
        .collect();
    // A terminal's lines keep inside the frame round its glass (Python lets
    // it cover them); the glass goes on behind it, beyond 0..1.
    let [cx, cy, share] = screen.open;
    if share < 1.0 && layout.is_some_and(gui::is_terminal) {
        let (mut u, mut v) = (cx, cy);
        for _ in 0..turns {
            (u, v) = unturn(u, v);
        }
        let (u, v) = (u - share / 2.0, v - share / 2.0);
        for k in 0..3 {
            origin[k] += right[k] * u + down[k] * v;
            right[k] *= share;
            down[k] *= share;
        }
        for q in &mut uv {
            *q = [(q[0] - u) / share, (q[1] - v) / share];
        }
    }
    Some(gui::frame_from_parts(polygon, uv, origin, right, down, normal))
}

/// A Prop's model placement: the model matrix's 3x3 columns and its
/// position (`_placement`), with the Rotate animation's turn `turn`.
pub fn placement_of(props: &Map, pos: V3, turn: crate::entity_rows::ModelTurn) -> ([[f64; 3]; 3], V3) {
    let m = crate::entity_rows::model_matrix(&crate::entity_rows::ClassFacts::unresolved(), props, turn);
    let col = |c: usize| [m[c * 4] as f64, m[c * 4 + 1] as f64, m[c * 4 + 2] as f64];
    ([col(0), col(1), col(2)], pos)
}

/// `gui_faces(thing)`: the materials of a Prop's layouts that are screens
/// of its model, in stored order.
pub fn thing_gui_faces(props: &Map, screens: &[Screen]) -> Vec<String> {
    let Some(held) = gui::layouts(props) else {
        return Vec::new();
    };
    held.iter()
        .filter(|(k, l)| l.as_object().is_some() && screens.iter().any(|s| s.material == ***k))
        .map(|(k, _)| k.to_string())
        .collect()
}

/// Whether a value is a layout dict (for callers matching Python's
/// `isinstance(layout, dict)`).
pub fn is_layout(v: &Value) -> bool {
    v.as_object().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OBJ: &str = "mtllib s.mtl\nv 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl case\nf 1/1 2/2 3/3\nusemtl screen\nf 1/1 2/2 3/3 4/4\n";
    const MTL: &str = "newmtl case\nKd 1 1 1\nnewmtl screen\nmap_Kd tools/gui.png\nKe 0.5 0.5 0.5\n";

    #[test]
    fn a_flat_screen_is_fitted_from_its_texture_coordinates() {
        // gui_models.fit_screen on this quad: origin (0, 1, 0), right
        // (2, 0, 0), down (0, -1, 0), normal (0, 0, 1), hull
        // [(0,0), (1,0), (1,1), (0,1)].
        let screens = read_screens_text(OBJ, |lib| (lib == "s.mtl").then(|| MTL.to_string()));
        assert_eq!(screens.len(), 1);
        let s = &screens[0];
        assert_eq!(s.material, "screen");
        let close = |a: V3, b: V3| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
        assert!(close(s.origin, [0.0, 1.0, 0.0]), "{:?}", s.origin);
        assert!(close(s.right, [2.0, 0.0, 0.0]));
        assert!(close(s.down, [0.0, -1.0, 0.0]));
        assert!(close(s.normal, [0.0, 0.0, 1.0]));
        assert_eq!(s.hull, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        assert!(s.emissive);
        // Told from its bytes as from its text, by the texture or the name;
        // and none without one.
        let library = |lib: &str| (lib == "s.mtl").then(|| MTL.to_string());
        assert_eq!(read_screens(OBJ.replace('\n', "\r\n").as_bytes(), library), screens);
        assert_eq!(
            read_screens(OBJ.replace("usemtl screen", "\tusemtl  tools/gui").as_bytes(), |_| None).len(),
            1
        );
        assert!(read_screens(OBJ.as_bytes(), |_| None).is_empty());
        // Placed at (10, 0, 0), unturned: a ray from the front meets it.
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let f = screen_frame(s, id, [10.0, 0.0, 0.0], None).unwrap();
        let (t, u, v) = f.ray_uv([11.5, 0.25, 50.0], [0.0, 0.0, -1.0], Some(128.0)).unwrap();
        assert_eq!((t, u, v), (50.0, 0.75, 0.75));
    }

    /// A frame that covers a tenth of the glass on every side: a terminal's
    /// lines keep inside it, any other GUI fills the glass; pointing at the
    /// middle finds the middle either way.
    #[test]
    fn a_terminals_text_keeps_inside_the_frame_round_its_glass() {
        let bar = |x0: f64, y0: f64, x1: f64, y1: f64| format!("v {x0} {y0} 1\nv {x1} {y0} 1\nv {x1} {y1} 1\nv {x0} {y1} 1\n");
        let text = format!(
            "v 0 0 0\nv 40 0 0\nv 40 30 0\nv 0 30 0\n{}{}{}{}vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
             usemtl tools/gui.png\nf 1/1 2/2 3/3 4/4\nusemtl plastic\nf 5 6 7 8\nf 9 10 11 12\nf 13 14 15 16\nf 17 18 19 20\n",
            bar(-2.0, 0.0, 4.0, 30.0),
            bar(36.0, 0.0, 42.0, 30.0),
            bar(-2.0, -2.0, 42.0, 3.0),
            bar(-2.0, 27.0, 42.0, 32.0)
        );
        let screens = read_screens_text(&text, |_| None);
        let s = &screens[0];
        assert!((s.open[0] - 0.5).abs() < 0.01 && (s.open[1] - 0.5).abs() < 0.01, "{:?}", s.open);
        assert!((0.76..=0.80).contains(&s.open[2]), "{:?}", s.open);
        let one = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let frame = |style: &str| {
            let layout = fio_json::parse(&format!(r#"{{"size": [640, 480], "style": "{style}", "elements": []}}"#)).unwrap();
            screen_frame(s, one, [0.0; 3], layout.as_object()).unwrap()
        };
        let (term, modern) = (frame("terminal"), frame("modern"));
        assert_eq!((modern.width, modern.height), (40.0, 30.0));
        assert_eq!(term.polygon, modern.polygon, "the glass itself is as large as ever");
        assert!(
            term.origin[0] >= 4.0 && term.origin[0] + term.right[0] <= 36.0,
            "{:?} {:?}",
            term.origin,
            term.right
        );
        assert!(
            term.origin[1] <= 27.0 && term.origin[1] + term.down[1] >= 3.0,
            "{:?} {:?}",
            term.origin,
            term.down
        );
        assert!(term.uv.iter().all(|q| q.iter().all(|c| !(0.0..=1.0).contains(c))));
        for f in [term, modern] {
            let (_, u, v) = f.ray_uv([20.0, 15.0, 9.0], [0.0, 0.0, -1.0], None).unwrap();
            assert!((u - 0.5).abs() < 0.02 && (v - 0.5).abs() < 0.02);
        }
    }

    /// gui_models.screens('Flat_Panel_Monitor.obj') and
    /// ('Retro_CRT_Monitor.obj') from the project's assets, as Python reads
    /// them (`python3 -I` at the repo root).
    #[test]
    fn project_monitors_have_the_screens_python_finds() {
        let root = crate::assets::default_project_root();
        let mut assets = Assets::new(&root);
        let mut cache = ModelScreens::default();
        let close = |a: V3, b: V3| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6);
        let flat = cache.get(&mut assets, "Flat_Panel_Monitor.obj");
        assert_eq!(flat.len(), 1);
        let s = &flat[0];
        assert_eq!(s.material, "screen");
        assert!(close(s.origin, [-14.77896, 25.62705, 0.5556]), "{:?}", s.origin);
        assert!(close(s.right, [29.55792, 0.0, 0.0]), "{:?}", s.right);
        assert!(close(s.down, [0.0, -16.62633, 0.0]), "{:?}", s.down);
        assert!(close(s.normal, [0.0, 0.0, 1.0]));
        assert!(s.emissive);
        assert_eq!(s.open, ALL_OPEN, "nothing stands in front of a flat panel");
        let crt = cache.get(&mut assets, "Retro_CRT_Monitor.obj");
        assert_eq!(crt.len(), 1);
        assert!(close(crt[0].origin, [-8.334, 19.446, 8.414562]), "{:?}", crt[0].origin);
        assert!(close(crt[0].right, [16.668, 0.0, 0.0]));
        assert!(close(crt[0].down, [0.0, -12.501, 0.0]));
    }
}
