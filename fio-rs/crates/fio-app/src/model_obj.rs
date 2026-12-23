//! Wavefront OBJ / MTL models for the renderers: a port of
//! `engine/obj_loader.py` (`OBJLoader.load_text`, `_load_mtl`,
//! `_parse_texture_map`, `detect_up_axis`, `import_origin_offset`,
//! `OBJ._build_gl_buffers`) and of the draw groups the model pass makes of
//! a loaded model (`ResourcesMixin._model_draw_groups`, HD_High's
//! `core_ext.model_draw_groups`).
//!
//! Precision as Python's: coordinates parse to `f64`, the up-axis turn and
//! the scale tag apply in `f64`, the import-origin repair works in
//! `float32`, and the vertex buffer is `float32`.
//!
//! The vertices are laid out in draw order: the groups (one per material,
//! in order of first use by a face) sorted opaque first, as
//! `_model_draw_groups` sorts the draws, so a model's opaque groups are
//! one vertex range and its clear ones (`d` / `Tr` below 1) the next. Each
//! vertex carries its group's index, so one draw covers every group of a
//! range and the shader reads the group's material by it.

use std::collections::HashMap;

/// `MAX_OBJ_FILE_BYTES`.
pub const MAX_OBJ_FILE_BYTES: usize = 256 * 1024 * 1024;
/// `MAX_OBJ_TRIANGLES`.
pub const MAX_OBJ_TRIANGLES: usize = 4_000_000;
/// `MAX_OBJ_VERTEX_RECORDS`.
pub const MAX_OBJ_VERTEX_RECORDS: usize = 6_000_000;
/// The most materials (Rust only): each is a draw of its own.
pub const MAX_MATERIALS: usize = fio_format::gltf::MAX_MATERIALS;

/// One vertex as the model pass reads it: position, normal, texture
/// coordinate (OBJ's, v up) and the index of its draw group.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ModelVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub group: u32,
}

/// A material's texture: the file it names where one exists
/// (`_resolve_model_texture_path`), and the name itself, which
/// `load_texture(name, 'textures')` falls back to.
#[derive(Clone, Debug, PartialEq)]
pub struct TexRef {
    /// A project-relative path that exists (read directly, flipped for GL).
    pub direct: Option<String>,
    /// The name as the material gives it.
    pub name: String,
    /// An image carried in the model file itself (a GLB's embedded or
    /// data-URI image): decoded from these bytes, not looked up.
    pub embedded: Option<Embedded>,
}

/// An image's bytes from inside a model, with the key the texture cache
/// files them under (`<model path>#<where>`, unique per model and image).
#[derive(Clone, PartialEq)]
pub struct Embedded {
    pub key: String,
    pub bytes: std::sync::Arc<[u8]>,
}

impl std::fmt::Debug for Embedded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Embedded({}, {} bytes)", self.key, self.bytes.len())
    }
}

/// One draw group (`ModelDrawGroup` / `HDModelDrawGroup`).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawGroup {
    /// Its vertices in [`Mesh::vertices`].
    pub start: u32,
    pub count: u32,
    pub alpha: f32,
    pub colour: [f32; 3],
    /// None: drawn in its colour (the lit program).
    pub texture: Option<TexRef>,
    /// The classic renderer's emission (a GLB's emissiveFactor; never an
    /// MTL's `Ke`).
    pub emissive: [f32; 3],
    /// Advanced's: an MTL's `Ke`, else the classic one.
    pub hd_emissive: [f32; 3],
    /// Advanced's `(roughness, metalness)` where the material gives them
    /// (`Pr` / `Pm`); None takes the environment's.
    pub surface: Option<[f32; 2]>,
}

/// A loaded model, ready to upload.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<ModelVertex>,
    /// In draw order (opaque first).
    pub groups: Vec<DrawGroup>,
    /// Where the clear groups begin (a vertex index).
    pub opaque_end: u32,
}

/// What reading a file needs: its bytes (`asset_bytes`) and whether one
/// exists (`asset_exists`), by project-relative path.
pub trait AssetSource {
    fn bytes(&mut self, rel: &str) -> Option<Vec<u8>>;
    fn exists(&mut self, rel: &str) -> bool;
    /// `asset_listdir`: the names in folder `rel`, sorted.
    fn list(&mut self, rel: &str) -> Vec<String>;
}

impl AssetSource for fio_sim::assets::Assets {
    fn bytes(&mut self, rel: &str) -> Option<Vec<u8>> {
        fio_sim::assets::Assets::bytes(self, rel)
    }
    fn exists(&mut self, rel: &str) -> bool {
        fio_sim::assets::Assets::exists(self, rel)
    }
    fn list(&mut self, rel: &str) -> Vec<String> {
        fio_sim::assets::Assets::list(self, rel)
    }
}

// -- paths --------------------------------------------------------------------

/// `confined_path` / `companion_path` lexically: `parts` joined with `/`,
/// `.` dropped and `..` cancelling the name before it; None for an absolute
/// or drive path, or one that climbs out.
pub fn join_confined(parts: &[&str]) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    for part in parts {
        let text = part.trim().replace('\\', "/");
        if text.is_empty() {
            continue;
        }
        if text.starts_with('/') || text.contains(':') || text.contains('\0') {
            return None;
        }
        for piece in text.split('/') {
            match piece {
                "" | "." => {}
                ".." => {
                    out.pop()?;
                }
                p => out.push(p.to_string()),
            }
        }
    }
    (!out.is_empty()).then(|| out.join("/"))
}

/// `confined_path('assets', *names)`: a path under `assets/` that does not
/// climb out of it.
pub fn under_assets(names: &[&str]) -> Option<String> {
    join_confined(names).map(|p| format!("assets/{p}"))
}

/// The folders an authored project path may start with
/// (`PROJECT_ASSET_FOLDERS`).
const PROJECT_FOLDERS: [&str; 2] = ["assets", "plugins"];

/// `project_asset_path(path)` for a relative path: normalised, and only
/// under one of the project's asset folders.
pub fn project_path(path: &str) -> Option<String> {
    let rel = join_confined(&[path])?;
    let first = rel.split('/').next()?;
    PROJECT_FOLDERS.contains(&first).then_some(rel)
}

/// `_load_model_file`'s file for an authored `model_path`: a bare name
/// under `assets/models`, else the project path as written; `root` makes an
/// absolute path inside the project relative.
pub fn model_file(
    src: &mut dyn AssetSource,
    root: &std::path::Path,
    filename: &str,
) -> Option<String> {
    let mut name = filename.trim().replace('\\', "/");
    if std::path::Path::new(&name).is_absolute() {
        let rel = std::path::Path::new(&name).strip_prefix(root).ok()?;
        name = rel.to_string_lossy().replace('\\', "/");
    } else if let Some(bare) = join_confined(&["assets", "models", &name]) {
        if src.exists(&bare) {
            return Some(bare);
        }
    }
    let full = project_path(&name)?;
    src.exists(&full).then_some(full)
}

fn dirname(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

// -- tags ---------------------------------------------------------------------

fn tag_text(comment: &str) -> String {
    comment
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .replace(' ', "")
}

/// `up_axis_tag(comment)`.
pub fn up_axis_tag(comment: &str) -> Option<char> {
    let value = tag_text(comment).strip_prefix("fio:up=")?.chars().next()?;
    matches!(value, 'y' | 'z').then_some(value)
}

/// `scale_tag(comment)`: `[0-9]*\.?[0-9]+(?:[eE][-+]?[0-9]+)?` at the start.
fn scale_tag(comment: &str) -> Option<f64> {
    let text = tag_text(comment);
    let rest = text.strip_prefix("fio:scale=")?.as_bytes();
    let digits = |from: usize| {
        rest.get(from..)
            .map_or(0, |r| r.iter().take_while(|b| b.is_ascii_digit()).count())
    };
    let int = digits(0);
    let mut end = int;
    if rest.get(int) == Some(&b'.') && digits(int + 1) > 0 {
        end = int + 1 + digits(int + 1);
    } else if int == 0 {
        return None;
    }
    if matches!(rest.get(end), Some(b'e' | b'E')) {
        let mut at = end + 1;
        if matches!(rest.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let exp = digits(at);
        if exp > 0 {
            end = at + exp;
        }
    }
    let value: f64 = std::str::from_utf8(&rest[..end]).ok()?.parse().ok()?;
    (value > 0.0 && value < 1e6 && value.is_finite()).then_some(value)
}

/// `detect_up_axis(vertices, tag)`.
pub fn detect_up_axis(vertices: &[[f64; 3]], tag: Option<char>) -> char {
    if let Some(t) = tag {
        return t;
    }
    if vertices.is_empty() {
        return 'y';
    }
    let (mut y_lo, mut y_hi, mut z_lo, mut z_hi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for v in vertices {
        y_lo = y_lo.min(v[1]);
        y_hi = y_hi.max(v[1]);
        z_lo = z_lo.min(v[2]);
        z_hi = z_hi.max(v[2]);
    }
    let (y_size, z_size) = (y_hi - y_lo, z_hi - z_lo);
    if z_size <= 0.0 || y_size <= 0.0 {
        return 'y';
    }
    let stands_on_z = z_lo.abs() <= 0.01 * z_size;
    let stands_on_y = y_lo.abs() <= 0.01 * y_size;
    let hangs_below_y = y_lo < -0.01 * y_size;
    let deep_along_z = z_size >= 0.5 * y_size;
    if stands_on_z && !stands_on_y && hangs_below_y && deep_along_z {
        'z'
    } else {
        'y'
    }
}

/// Python's `float(text)` for the forms OBJ files hold; what is no finite
/// `f32` is 0 (Rust only), as for collision.
fn py_float(text: &str) -> Option<f64> {
    let v = text.parse::<f64>().ok()?;
    Some(if (v as f32).is_finite() { v } else { 0.0 })
}

/// `OBJLoader._resolve_index`: a 1-based (or negative, relative) index
/// into a table of `length`, or -1.
fn resolve_index(value: &str, length: usize) -> i64 {
    if value.is_empty() {
        return -1;
    }
    let Ok(index) = value.parse::<i64>() else {
        return -1;
    };
    let index = match index {
        i if i > 0 => i - 1,
        i if i < 0 => length as i64 + i,
        _ => return -1,
    };
    if (0..length as i64).contains(&index) {
        index
    } else {
        -1
    }
}

// -- MTL ------------------------------------------------------------------------

/// One `newmtl` (`OBJLoader._load_mtl`'s dict).
#[derive(Clone, Debug, PartialEq)]
pub struct MtlMaterial {
    pub colour: [f64; 3],
    pub alpha: f64,
    pub texture: Option<String>,
    /// The folder of the MTL that named the texture (`mtl_dir`).
    pub mtl_dir: String,
    pub hd_emissive: Option<[f64; 3]>,
    pub roughness: Option<f64>,
    pub metallic: Option<f64>,
}

impl Default for MtlMaterial {
    fn default() -> Self {
        MtlMaterial {
            colour: [0.8; 3],
            alpha: 1.0,
            texture: None,
            mtl_dir: String::new(),
            hd_emissive: None,
            roughness: None,
            metallic: None,
        }
    }
}

/// `_parse_texture_map(parts)`: the file name after any map options.
pub fn parse_texture_map(parts: &[&str]) -> Option<String> {
    let mut i = 0;
    while i < parts.len() {
        let token = parts[i];
        if !token.starts_with('-') {
            let name = parts[i..].join(" ");
            return Some(name.trim().trim_matches('"').replace('\\', "/"));
        }
        let args = match token.to_lowercase().as_str() {
            "-blendu" | "-blendv" | "-boost" | "-texres" | "-clamp" | "-bm" | "-imfchan"
            | "-type" => 1,
            "-mm" => 2,
            "-o" | "-s" | "-t" => 3,
            _ => 0,
        };
        i += 1 + args;
    }
    None
}

/// Parse an MTL's text into `materials` (later `newmtl`s of a name replace
/// earlier ones).
pub fn parse_mtl(text: &str, mtl_dir: &str, materials: &mut Vec<(String, MtlMaterial)>) {
    let mut current: Option<usize> = None;
    let named = materials.iter().enumerate();
    let mut at: HashMap<String, usize> = named.map(|(i, (n, _))| (n.clone(), i)).collect();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let Some(&keyword) = parts.first() else {
            continue;
        };
        if keyword == "newmtl" && parts.len() > 1 {
            let name = parts[1..].join(" ");
            let fresh = MtlMaterial::default();
            match at.get(&name).copied() {
                Some(i) => {
                    materials[i].1 = fresh;
                    current = Some(i);
                }
                None if materials.len() >= MAX_MATERIALS => current = None,
                None => {
                    at.insert(name.clone(), materials.len());
                    materials.push((name, fresh));
                    current = Some(materials.len() - 1);
                }
            }
            continue;
        }
        let Some(cur) = current else { continue };
        let mtl = &mut materials[cur].1;
        let three = || -> Option<[f64; 3]> {
            Some([
                py_float(parts[1])?,
                py_float(parts[2])?,
                py_float(parts[3])?,
            ])
        };
        match keyword {
            "Kd" if parts.len() >= 4 => {
                if let Some(c) = three() {
                    mtl.colour = c;
                }
            }
            "Ke" if parts.len() >= 4 => {
                if let Some(c) = three() {
                    mtl.hd_emissive = Some(c);
                }
            }
            "Pr" | "Pm" if parts.len() > 1 => {
                if let Some(v) = py_float(parts[1]).filter(|v| v.is_finite()) {
                    let v = v.clamp(0.0, 1.0);
                    if keyword == "Pr" {
                        mtl.roughness = Some(v);
                    } else {
                        mtl.metallic = Some(v);
                    }
                }
            }
            "d" | "Tr" if parts.len() > 1 => {
                if let Some(v) = py_float(parts[1]).filter(|v| v.is_finite()) {
                    let a = if keyword == "Tr" { 1.0 - v } else { v };
                    mtl.alpha = a.clamp(0.0, 1.0);
                }
            }
            "map_Kd" | "map_Ka" if parts.len() > 1 => {
                if let Some(t) = parse_texture_map(&parts[1..]).filter(|t| !t.is_empty()) {
                    mtl.texture = Some(t);
                    mtl.mtl_dir = mtl_dir.to_string();
                }
            }
            _ => {}
        }
    }
}

/// `_resolve_model_texture_path(material, name)`: beside the MTL, then
/// `assets/textures`, `assets/models`, then the project path as written.
pub fn resolve_texture(src: &mut dyn AssetSource, mtl_dir: &str, name: &str) -> TexRef {
    let name = name.trim().trim_matches('"').to_string();
    let mut candidates = Vec::new();
    if !mtl_dir.is_empty() {
        candidates.push(join_confined(&[mtl_dir, &name]));
    }
    candidates.push(join_confined(&["assets", "textures", &name]));
    candidates.push(join_confined(&["assets", "models", &name]));
    candidates.push(project_path(&name));
    let direct = candidates.into_iter().flatten().find(|p| src.exists(p));
    TexRef {
        direct,
        name,
        embedded: None,
    }
}

// -- OBJ ------------------------------------------------------------------------

/// What `OBJLoader.load_text` leaves: the tables (tags applied), the faces
/// packed, and the material library's name.
#[derive(Debug, Default)]
pub struct ObjData {
    pub vertices: Vec<[f64; 3]>,
    pub texcoords: Vec<[f64; 2]>,
    pub normals: Vec<[f64; 3]>,
    /// `(v, vt, vn)` per corner, flat; -1 where missing.
    corners: Vec<[i64; 3]>,
    /// Face k's corners are `starts[k]..starts[k + 1]`.
    starts: Vec<usize>,
    /// Per face, its material (an index into `material_names`).
    face_material: Vec<u32>,
    /// In order of first use by a face (None: before any `usemtl`).
    pub material_names: Vec<Option<String>>,
    pub mtllib: Option<String>,
}

/// `OBJLoader.load_text`. None where Python's returns False (over a cap).
pub fn parse_obj(text: &str) -> Option<ObjData> {
    let mut d = ObjData {
        starts: vec![0],
        ..Default::default()
    };
    let mut records = 0usize;
    let mut triangles = 0usize;
    let mut current: Option<String> = None;
    let mut material_id: Option<u32> = None;
    let mut ids: HashMap<Option<String>, u32> = HashMap::new();
    let mut up_tag = None;
    let mut scale = None;
    // newline=None: \n, \r\n and \r alike.
    for line in text.split(['\n', '\r']) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            up_tag = up_axis_tag(line).or(up_tag);
            scale = scale_tag(line).or(scale);
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let Some(&keyword) = parts.first() else {
            continue;
        };
        if matches!(keyword, "v" | "vt" | "vn") {
            records += 1;
            if records > MAX_OBJ_VERTEX_RECORDS {
                return None;
            }
        }
        match keyword {
            "v" if parts.len() >= 4 => {
                let v = (|| {
                    Some([
                        py_float(parts[1])?,
                        py_float(parts[2])?,
                        py_float(parts[3])?,
                    ])
                })();
                d.vertices.push(v.unwrap_or([0.0; 3]));
            }
            "vt" if parts.len() >= 3 => {
                let t = (|| Some([py_float(parts[1])?, py_float(parts[2])?]))();
                d.texcoords.push(t.unwrap_or([0.0; 2]));
            }
            "vn" if parts.len() >= 4 => {
                let n = (|| {
                    Some([
                        py_float(parts[1])?,
                        py_float(parts[2])?,
                        py_float(parts[3])?,
                    ])
                })();
                d.normals.push(n.unwrap_or([0.0; 3]));
            }
            "f" if parts.len() >= 4 => {
                triangles += parts.len() - 3;
                if triangles > MAX_OBJ_TRIANGLES {
                    return None;
                }
                let (nv, nt, nn) = (d.vertices.len(), d.texcoords.len(), d.normals.len());
                for fp in &parts[1..] {
                    let mut it = fp.split('/');
                    let v = it.next().unwrap_or("");
                    let t = it.next().unwrap_or("");
                    let n = it.next().unwrap_or("");
                    d.corners.push([
                        resolve_index(v, nv),
                        resolve_index(t, nt),
                        resolve_index(n, nn),
                    ]);
                }
                d.starts.push(d.corners.len());
                let id = *material_id.get_or_insert_with(|| {
                    *ids.entry(current.clone()).or_insert_with(|| {
                        d.material_names.push(current.clone());
                        (d.material_names.len() - 1) as u32
                    })
                });
                if ids.len() > MAX_MATERIALS {
                    return None;
                }
                d.face_material.push(id);
            }
            "usemtl" if parts.len() > 1 => {
                current = Some(parts[1..].join(" "));
                material_id = None;
            }
            "mtllib" if parts.len() > 1 => d.mtllib = Some(parts[1..].join(" ")),
            _ => {}
        }
    }
    if detect_up_axis(&d.vertices, up_tag) == 'z' {
        for v in d.vertices.iter_mut().chain(d.normals.iter_mut()) {
            *v = [v[0], v[2], -v[1]];
        }
    }
    if let Some(s) = scale.filter(|&s| s != 1.0) {
        for v in &mut d.vertices {
            *v = [v[0] * s, v[1] * s, v[2] * s];
        }
    }
    Some(d)
}

/// `import_origin_offset(vertices)`, in `float32`.
pub fn import_origin_offset(vertices: &[[f32; 3]]) -> [f32; 3] {
    if vertices.is_empty() {
        return [0.0; 3];
    }
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for v in vertices {
        for a in 0..3 {
            lo[a] = lo[a].min(v[a]);
            hi[a] = hi[a].max(v[a]);
        }
    }
    let mut out = [0.0f32; 3];
    for a in 0..3 {
        let centre = (lo[a] + hi[a]) * 0.5;
        let threshold = ((hi[a] - lo[a]) * 0.5 * 4.0).max(2.0);
        if centre.abs() > threshold {
            out[a] = centre;
        }
    }
    out
}

/// A material as the draw groups read it (`materials.get(name, default)`).
fn material_of<'a>(materials: &'a [(String, MtlMaterial)], name: &str) -> Option<&'a MtlMaterial> {
    materials.iter().find(|(n, _)| n == name).map(|(_, m)| m)
}

/// `_load_mtl`: the materials of the OBJ at `path`, from its library or,
/// when that is missing, a base-colour texture found beside the model.
pub fn load_materials(
    src: &mut dyn AssetSource,
    path: &str,
    d: &ObjData,
) -> Vec<(String, MtlMaterial)> {
    let mut materials = Vec::new();
    if let Some(lib) = &d.mtllib {
        let mtl_path = join_confined(&[dirname(path), lib]);
        let text = mtl_path
            .as_ref()
            .and_then(|p| src.bytes(p))
            .and_then(|b| String::from_utf8(b).ok());
        match (mtl_path, text) {
            (Some(p), Some(text)) => parse_mtl(&text, dirname(&p), &mut materials),
            _ => discover_base_colour(src, path, d, &mut materials),
        }
    }
    materials
}

/// `_discover_base_color_texture`: `<model>_BaseColor.png` in the model's
/// folder or one just below it, for an OBJ exported without its library.
fn discover_base_colour(
    src: &mut dyn AssetSource,
    path: &str,
    d: &ObjData,
    materials: &mut Vec<(String, MtlMaterial)>,
) {
    let dir = dirname(path);
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.rfind('.').filter(|&i| i > 0).map_or(file, |i| &file[..i]);
    let expected = format!("{}_basecolor.png", stem.to_lowercase());
    let mut found = None;
    for entry in src.list(dir) {
        let at = format!("{dir}/{entry}");
        if entry.to_lowercase() == expected && src.exists(&at) {
            found = Some((dir.to_string(), entry));
            break;
        }
        let below = src.list(&at);
        let child = below
            .into_iter()
            .find(|c| c.to_lowercase() == expected && src.exists(&format!("{at}/{c}")));
        if let Some(child) = child {
            found = Some((at, child));
            break;
        }
    }
    let Some((mtl_dir, name)) = found else { return };
    let material = MtlMaterial {
        colour: [1.0; 3],
        texture: Some(name),
        mtl_dir,
        ..Default::default()
    };
    let named = d.material_names.iter().flatten().filter(|n| !n.is_empty());
    materials.extend(named.map(|n| (n.clone(), material.clone())));
    if materials.is_empty() {
        materials.push(("default".to_string(), material));
    }
}

/// `OBJ(filepath)` then `_model_draw_groups`: the model at project path
/// `path`, read through `src`. None when it does not load (Python's
/// `is_loaded` false) or has no triangles to draw.
pub fn load_obj(src: &mut dyn AssetSource, path: &str) -> Option<Mesh> {
    let bytes = src.bytes(path)?;
    if bytes.len() > MAX_OBJ_FILE_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let d = parse_obj(&text)?;
    let materials = load_materials(src, path, &d);
    let mesh = build_mesh(&d, &materials, |dir, name| resolve_texture(src, dir, name));
    (!mesh.vertices.is_empty()).then_some(mesh)
}

/// `OBJ._build_gl_buffers` and the draw groups: vertices fanned and laid
/// out material by material (order of first use), the groups sorted
/// opaque first and the vertices with them.
pub fn build_mesh(
    d: &ObjData,
    materials: &[(String, MtlMaterial)],
    mut texture: impl FnMut(&str, &str) -> TexRef,
) -> Mesh {
    // `_repair_import_origin`, in float32.
    let mut positions: Vec<[f32; 3]> = d.vertices.iter().map(|v| v.map(|c| c as f32)).collect();
    let offset = import_origin_offset(&positions);
    if offset.iter().any(|o| o.abs() > 0.0) {
        for p in &mut positions {
            for a in 0..3 {
                p[a] -= offset[a];
            }
        }
    }
    let normals: Vec<[f32; 3]> = d.normals.iter().map(|v| v.map(|c| c as f32)).collect();
    let uvs: Vec<[f32; 2]> = d.texcoords.iter().map(|v| v.map(|c| c as f32)).collect();

    // Fan every face into (0, k, k + 1), per material in first-use order
    // (a stable sort by material keeps the file order within one).
    let materials_n = d.material_names.len();
    let mut per_material: Vec<Vec<[usize; 3]>> = vec![Vec::new(); materials_n];
    for (k, &m) in d.face_material.iter().enumerate() {
        let (first, end) = (d.starts[k], d.starts[k + 1]);
        for j in 1..(end - first).saturating_sub(1) {
            per_material[m as usize].push([first, first + j, first + j + 1]);
        }
    }
    let corner = |c: usize, group: u32| -> ModelVertex {
        let [vi, ti, ni] = d.corners[c];
        let mut v = ModelVertex {
            normal: [0.0, 1.0, 0.0],
            group,
            ..Default::default()
        };
        if vi >= 0 && (vi as usize) < positions.len() {
            v.pos = positions[vi as usize];
        }
        if ni >= 0 && (ni as usize) < normals.len() {
            v.normal = normals[ni as usize];
        }
        if ti >= 0 && (ti as usize) < uvs.len() {
            v.uv = uvs[ti as usize];
        }
        v
    };

    // The groups (`OBJ.groups`, then `_model_draw_groups`).
    let default = MtlMaterial::default();
    let mut groups: Vec<(DrawGroup, usize)> = Vec::new();
    for (rank, name) in d.material_names.iter().enumerate() {
        let tris = per_material[rank].len();
        if tris == 0 {
            continue;
        }
        let name = name.as_deref().unwrap_or("default");
        let m = material_of(materials, name).unwrap_or(&default);
        let colour = m.colour.map(|c| c as f32);
        let surface = (m.roughness.is_some() || m.metallic.is_some()).then(|| {
            [
                m.roughness.unwrap_or(0.8) as f32,
                m.metallic.unwrap_or(0.0) as f32,
            ]
        });
        groups.push((
            DrawGroup {
                start: 0,
                count: (tris * 3) as u32,
                alpha: m.alpha as f32,
                colour,
                texture: m.texture.as_deref().map(|t| texture(&m.mtl_dir, t)),
                emissive: [0.0; 3],
                hd_emissive: m.hd_emissive.map_or([0.0; 3], |e| e.map(|c| c as f32)),
                surface,
            },
            rank,
        ));
    }
    // Ink and edge geometry first, then the acrylic (a stable sort).
    groups.sort_by_key(|(g, _)| g.alpha < 1.0);
    let total: usize = groups.iter().map(|(g, _)| g.count as usize).sum();
    let mut vertices = Vec::with_capacity(total);
    let mut opaque_end = 0;
    let mut out = Vec::with_capacity(groups.len());
    for (index, (mut g, rank)) in groups.into_iter().enumerate() {
        g.start = vertices.len() as u32;
        for tri in &per_material[rank] {
            for &c in tri {
                vertices.push(corner(c, index as u32));
            }
        }
        if g.alpha >= 1.0 {
            opaque_end = vertices.len() as u32;
        }
        out.push(g);
    }
    Mesh {
        vertices,
        groups: out,
        opaque_end,
    }
}

/// `_faces.triangles()`: every face fanned into `(0, k, k + 1)`, in file
/// order, as `(v, vt, vn)` corners (-1 where missing) and the face's
/// material (an index into `material_names`). The Asset Browser's model
/// thumbnails draw these.
impl ObjData {
    pub fn triangles(&self) -> Vec<([[i64; 3]; 3], u32)> {
        let mut out = Vec::new();
        for (k, &m) in self.face_material.iter().enumerate() {
            let (first, end) = (self.starts[k], self.starts[k + 1]);
            for j in 1..(end - first).saturating_sub(1) {
                out.push((
                    [
                        self.corners[first],
                        self.corners[first + j],
                        self.corners[first + j + 1],
                    ],
                    m,
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Files(Vec<(&'static str, &'static str)>);
    impl AssetSource for Files {
        fn bytes(&mut self, rel: &str) -> Option<Vec<u8>> {
            self.0
                .iter()
                .find(|(p, _)| *p == rel)
                .map(|(_, t)| t.as_bytes().to_vec())
        }
        fn exists(&mut self, rel: &str) -> bool {
            self.0.iter().any(|(p, _)| *p == rel)
        }
        fn list(&mut self, rel: &str) -> Vec<String> {
            let below = |p: &&str| Some(p.strip_prefix(rel)?.strip_prefix('/')?.to_string());
            let names = self.0.iter().filter_map(|(p, _)| below(p));
            let first = names.map(|n| n.split('/').next().unwrap_or("").to_string());
            first.collect::<std::collections::BTreeSet<_>>().into_iter().collect()
        }
    }

    #[test]
    fn a_base_colour_stands_in_for_a_missing_library() {
        let obj = "mtllib gone.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nusemtl body\nf 1 2 3\n";
        let mut files = Files(vec![
            ("assets/models/Lamp.obj", obj),
            ("assets/models/a/other_BaseColor.png", ""),
            ("assets/models/maps/lamp_BaseColor.png", ""),
        ]);
        let mesh = load_obj(&mut files, "assets/models/Lamp.obj").unwrap();
        assert_eq!(mesh.groups[0].colour, [1.0; 3]);
        assert_eq!(
            mesh.groups[0].texture.as_ref().unwrap().direct.as_deref(),
            Some("assets/models/maps/lamp_BaseColor.png")
        );
    }

    #[test]
    fn faces_fan_by_material_first_use_and_clear_groups_go_last() {
        let obj = "mtllib m.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 1\n\
                   usemtl glass\nf 1/1 2/2 3/1\nusemtl ink\nf 1 2 3 4\nusemtl glass\nf 1 3 4\n";
        let mtl =
            "newmtl glass\nKd 0.1 0.2 0.3\nd 0.5\nnewmtl ink\nKd 1 0 0\nmap_Kd ink.png\nPr 0.25\n";
        let mut files = Files(vec![
            ("assets/models/x.obj", obj),
            ("assets/models/m.mtl", mtl),
            ("assets/models/ink.png", ""),
        ]);
        let mesh = load_obj(&mut files, "assets/models/x.obj").unwrap();
        // ink (opaque, 2 triangles) first, then glass (clear, 2 triangles).
        assert_eq!(mesh.groups.len(), 2);
        assert_eq!((mesh.groups[0].start, mesh.groups[0].count), (0, 6));
        assert_eq!((mesh.groups[1].start, mesh.groups[1].count), (6, 6));
        assert_eq!(mesh.opaque_end, 6);
        assert_eq!(mesh.groups[0].colour, [1.0, 0.0, 0.0]);
        assert_eq!(mesh.groups[0].surface, Some([0.25, 0.0]));
        assert_eq!(
            mesh.groups[0].texture.as_ref().unwrap().direct.as_deref(),
            Some("assets/models/ink.png")
        );
        assert_eq!(mesh.groups[1].alpha, 0.5);
        assert!(mesh.groups[1].texture.is_none());
        // The quad fanned into (1 2 3) (1 3 4); groups by vertex.
        let p: Vec<[f32; 3]> = mesh.vertices[..6].iter().map(|v| v.pos).collect();
        assert_eq!(
            p,
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0]
            ]
        );
        assert!(mesh.vertices[..6].iter().all(|v| v.group == 0));
        assert!(mesh.vertices[6..].iter().all(|v| v.group == 1));
        // A corner with no normal gets (0, 1, 0); with a texcoord, its own.
        assert_eq!(mesh.vertices[6].normal, [0.0, 1.0, 0.0]);
        assert_eq!(mesh.vertices[7].uv, [1.0, 1.0]);
    }

    #[test]
    fn tags_and_origin_repair() {
        // Z-up tag: (x, y, z) -> (x, z, -y); scale after the turn.
        let d = parse_obj("# fio:up=z\n# fio:scale=2\nv 1 2 3\nvn 0 0 1\n").unwrap();
        assert_eq!(d.vertices, [[2.0, 6.0, -4.0]]);
        assert_eq!(d.normals, [[0.0, 1.0, 0.0]]);
        // Far from its origin on x only: x is centred.
        let off = import_origin_offset(&[[1000.0, 0.0, 0.0], [1010.0, 5.0, 1.0]]);
        assert_eq!(off, [1005.0, 0.0, 0.0]);
        assert_eq!(scale_tag("# fio:scale=0.5556"), Some(0.5556));
        assert_eq!(scale_tag("# fio:scale=1e-3x"), Some(0.001));
        assert_eq!(scale_tag("# fio:scale=abc"), None);
        assert_eq!(resolve_index("-1", 4), 3);
        assert_eq!(resolve_index("5", 4), -1);
        assert_eq!(resolve_index("", 4), -1);
    }

    #[test]
    fn a_model_of_very_many_materials_ends() {
        let began = std::time::Instant::now();
        let names = |n: usize, word: &str| (0..n).map(|i| format!("{word} m{i}\n")).collect::<String>();
        let mut many = Vec::new();
        parse_mtl(&names(300_000, "newmtl"), "", &mut many);
        assert_eq!(many.len(), MAX_MATERIALS);
        let faces = names(300_000, "usemtl").replace('\n', "\nf 1 1 1\n");
        assert!(parse_obj(&format!("v 0 0 0\n{faces}")).is_none());
        let few = names(9_000, "usemtl").replace('\n', "\nf 1 1 1\n");
        let d = parse_obj(&format!("v 0 0 0\n{few}{few}")).unwrap();
        assert_eq!((d.material_names.len(), d.face_material[9_001]), (9_000, 1));
        assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    }

    #[test]
    fn paths_stay_in_the_project() {
        assert_eq!(
            join_confined(&["assets/models/1970s", "../x.png"]).unwrap(),
            "assets/models/x.png"
        );
        assert!(join_confined(&["assets", "../../etc/passwd"]).is_none());
        assert!(project_path("/etc/passwd").is_none());
        assert!(project_path("maps/x.obj").is_none());
        assert_eq!(
            parse_texture_map(&["-s", "1", "1", "1", "a", "b.png"]).unwrap(),
            "a b.png"
        );
        let mut files = Files(vec![("assets/models/ball.obj", "")]);
        let root = std::path::Path::new("/proj");
        assert_eq!(
            model_file(&mut files, root, "ball.obj").unwrap(),
            "assets/models/ball.obj"
        );
        assert_eq!(
            model_file(&mut files, root, "assets/models/ball.obj").unwrap(),
            "assets/models/ball.obj"
        );
        assert!(model_file(&mut files, root, "nope.obj").is_none());
    }
}
