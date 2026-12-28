//! Load a shipped map through the full fio-world pipeline and turn the
//! world's brushes into a triangle mesh (positions, normals, colours).

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::OsUuids;
use fio_geometry::{brush, faces, kinds};
use fio_world::store::brush_flags as bf;
use fio_world::World;

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub brushes_total: usize,
    pub brushes_drawn: usize,
    pub bounds: ([f64; 3], [f64; 3]),
}

pub fn load_world(path: &str) -> Result<World, String> {
    let bytes = fio_format::pack_maps::read(path.as_ref()).map_err(|e| format!("{path}: {e}"))?;
    let doc = fio_json::parse_bytes(&bytes).map_err(|e| format!("{path}: {e:?}"))?;
    load_doc(&doc)
}

/// Load a map document (already parsed) through the full pipeline.
pub fn load_doc(doc: &fio_json::Value) -> Result<World, String> {
    let reg = Registry::core(EntityEnv::default());
    let mut cx = EntityContext::deterministic();
    let mut ids = OsUuids;
    let (world, report) = fio_world::load::load_map(doc, &reg, &mut cx, &mut ids, || {
        "1970-01-01T00:00:00".into()
    })
    .map_err(|e| format!("load_map: {e:?}"))?;
    for w in report.warnings.iter().take(5) {
        eprintln!("map warning: {}", fio_format::user_files::said(&w));
    }
    Ok(world)
}

/// First PlayerStart position, if any.
pub fn player_start(world: &World) -> Option<[f64; 3]> {
    let i = world
        .things
        .kind
        .iter()
        .position(|k| &**k == "playerstart")?;
    let p = world.things.pos[i];
    Some([p.x, p.y, p.z])
}

/// Whether the 3D view draws this brush at all (tool, trigger, volume and
/// hidden brushes are not drawn).
pub fn brush_drawn(rec: &fio_json::Map, flags: u16) -> bool {
    !(flags & (bf::HIDDEN | bf::DISABLED | bf::TRIGGER | bf::WATER) != 0
        || kinds::is_water_or_fog(rec)
        || kinds::is_gravity_volume(rec)
        || kinds::is_section(rec)
        || faces::is_clip(rec)
        // Glass has its own pass in Python (the scene behind, refracted):
        // not drawn until that is ported, rather than drawn opaque.
        || rec.get("shader").and_then(fio_json::Value::as_str) == Some("Glass"))
}

/// A 3D vertex: position, normal, colour, face bits, texture UV, layer,
/// and the face's axes of u and v as six halves in three words
/// (`hd_material::pack_axes`; zero: none), for Advanced's normal and
/// parallax mapping.
pub type Vertex = [f32; 16];
/// Vertex float holding the face bits.
pub const V_BITS: usize = 9;
/// Vertex float holding the texture layer (`textures::Textures`).
pub const V_LAYER: usize = 12;
/// First of the three vertex words holding the face's axes.
pub const V_AXES: usize = 13;

/// Face bit: the face's texture is nodraw. Drawn while editing, dropped in
/// Play and by Filter > Nodraw, by the renderer (Python's `RUN_NODRAW`), so
/// neither rewrites the mesh.
pub const FACE_NODRAW: f32 = 1.0;

/// Face bit: drawn in its colour, unlit (the entity markers).
pub const FACE_UNLIT: f32 = 2.0;

/// Face bits: an unlit marker for an entity Play draws through no pass (a
/// PlayerStart, a light, a logic entity: Python shows them only while
/// editing). Dropped by the renderer while playing.
pub const FACE_EDITOR_MARKER: f32 = 3.0;

/// Face bit: a mirror (`tools/mirror.jpg`): drawn as plain dark glass, lit
/// and fogged as any face; the reflection is laid over it
/// (`mirror_views`).
pub const FACE_MIRROR: f32 = 4.0;

/// Face bit: neon (an emissive Glow brush): lit by the map's ambient but by
/// no lamp, so it is as bright at its ends as beside its own light.
pub const FACE_NEON: f32 = 5.0;

/// Face bits: the flags of a cable, and a cable. As any face in Play; while
/// editing as bright as they are, and a dark cable light (owner: they are
/// hard to see in a dark room).
pub const FACE_FLAGS: f32 = 6.0;
pub const FACE_CABLE: f32 = 7.0;

/// The glass of a mirror that shows nothing: past the view distance, or
/// seen in another mirror.
pub const MIRROR_GLASS: [f32; 3] = [0.12, 0.135, 0.15];

/// A face texture's layer and source pixel size (`_texture_pixel_size`).
pub type TextureOf<'a> = &'a mut dyn FnMut(&str) -> (u32, (u32, u32));

/// Python's pixel size for a texture that did not load.
pub const UNLOADED_SIZE: (u32, u32) = (128, 128);

/// `normalize_color(rgb, default)`: 0-255 or 0-1 components.
pub(crate) fn normalize_color(v: Option<&fio_json::Value>) -> [f32; 3] {
    let a = match v.and_then(fio_json::Value::as_array) {
        Some(a) if a.len() >= 3 => a,
        _ => return [0.8, 0.8, 0.8],
    };
    let c = |i: usize| {
        let x = a[i].as_f64().unwrap_or(0.0) as f32;
        if x > 1.0 {
            x / 255.0
        } else {
            x
        }
    };
    [c(0), c(1), c(2)]
}

/// What a textured brush's textures are multiplied by: its `tint`, else its
/// `colour`; white without one, and for the grey a brush has by default
/// (what the colour's Reset writes). Rust only: Python draws them in white.
pub fn texture_tint(rec: &fio_json::Map) -> [f32; 3] {
    let own = rec.get("tint").filter(|v| v.truthy());
    let list = |v: Option<&fio_json::Value>| {
        v.and_then(fio_json::Value::as_array)
            .is_some_and(|a| a.len() >= 3)
    };
    let colour = rec.get("colour");
    if list(own) {
        normalize_color(own)
    } else if own.is_none() && list(colour) && normalize_color(colour) != [0.8; 3] {
        normalize_color(colour)
    } else {
        [1.0; 3]
    }
}

/// One face corner's texture coordinate: the face-space base `(bu, bv)`
/// (0..1 across the face) turned by `angle` about the face centre, then
/// scaled and shifted, as `textured.vert` does. Affine in the base, so
/// working it out per vertex is the shader's interpolation exactly. `v` is
/// flipped: Python uploads images bottom row first.
pub(crate) fn face_uv(
    bu: f64,
    bv: f64,
    angle: f64,
    scale: (f64, f64),
    shift: (f64, f64),
) -> [f64; 2] {
    let (s, c) = angle.sin_cos();
    let (x, y) = (bu - 0.5, bv - 0.5);
    let (rx, ry) = (x * c - y * s, x * s + y * c);
    let u = (rx + 0.5) * scale.0 + shift.0;
    let v = (ry + 0.5) * scale.1 + shift.1;
    [u, 1.0 - v]
}

/// The texture coordinates of a face's corners `pts`, as it is drawn: of an
/// angled brush (`convex`) or of the box at `pos`, `size`; `px`: its
/// texture's size in pixels.
pub(crate) fn face_uvs(
    convex: bool,
    (pos, size): ([f64; 3], [f64; 3]),
    face: &fio_geometry::convex::Face,
    pts: &[fio_math::DVec3],
    mat: &faces::Material,
    px: (f64, f64),
) -> Vec<[f64; 2]> {
    // Face-space base coordinates and the natural repeats.
    let (base, extent): (Vec<(f64, f64)>, (f64, f64)) = if convex {
        let (ua, va) = face
            .uv_axes
            .unwrap_or_else(|| fio_geometry::planes::render_uv_axes(face.normal));
        let d = |p: &fio_math::DVec3, a: &fio_math::DVec3| p.x * a.x + p.y * a.y + p.z * a.z;
        let us: Vec<f64> = pts.iter().map(|p| d(p, &ua)).collect();
        let vs: Vec<f64> = pts.iter().map(|p| d(p, &va)).collect();
        let lo = |v: &[f64]| v.iter().cloned().fold(f64::INFINITY, f64::min);
        let hi = |v: &[f64]| v.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let (u0, v0) = (lo(&us), lo(&vs));
        let (eu, ev) = ((hi(&us) - u0).max(1e-6), (hi(&vs) - v0).max(1e-6));
        (
            us.iter()
                .zip(&vs)
                .map(|(u, v)| ((u - u0) / eu, (v - v0) / ev))
                .collect(),
            (eu, ev),
        )
    } else {
        let local = |p: &fio_math::DVec3, k: usize| {
            let c = [p.x, p.y, p.z][k];
            if size[k] != 0.0 {
                (c - pos[k]) / size[k]
            } else {
                0.0
            }
        };
        let tag = face.tag_str().unwrap_or("");
        let base = pts
            .iter()
            .map(|p| {
                let (x, y, z) = (local(p, 0), local(p, 1), local(p, 2));
                match tag {
                    "south" | "north" => (x + 0.5, y + 0.5),
                    "west" | "east" => (y + 0.5, 0.5 - z),
                    _ => (x + 0.5, 0.5 - z),
                }
            })
            .collect();
        // Python's extents: Z by Y on the X faces (u runs along Y).
        let extent = match tag {
            "south" | "north" => (size[0], size[1]),
            "west" | "east" => (size[2], size[1]),
            _ => (size[0], size[2]),
        };
        (base, extent)
    };
    let scale = if mat.natural {
        (extent.0 / px.0, extent.1 / px.1)
    } else {
        mat.uv_scale.unwrap_or((1.0, 1.0))
    };
    let angle = mat.uv_angle.to_radians();
    base.iter()
        .map(|&(bu, bv)| face_uv(bu, bv, angle, scale, mat.uv_shift))
        .collect()
}

/// Append one brush's faces to `verts` / `indices` (relative to the start
/// of `verts`), as the Classic renderer draws them: a textured brush
/// (`CLASS_TEXTURED`) samples each face's texture in [`texture_tint`], any other in
/// its colour (`tint`, else `colour`, else 0.8 grey) on the white layer.
/// UVs follow Python: a box face's fixed cube coordinates, an angled face's
/// projection fitted to its own extent; natural faces repeat once per
/// texture pixel size. Caulk faces are left out; nodraw faces are kept,
/// tagged [`FACE_NODRAW`]; the other tool faces (clip, trigger, gravity)
/// are left out. Without `tex` every face is on layer 0 at Python's
/// unloaded size. Returns whether any face was emitted.
pub fn brush_mesh(
    rec: &fio_json::Map,
    flags: u16,
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    mut tex: Option<TextureOf>,
) -> bool {
    if !brush_drawn(rec, flags) {
        return false;
    }
    if brush::is_curve(rec) {
        let m = crate::curve_mesh::mesh(rec, None);
        return m.is_some_and(|m| crate::curve_mesh::emit(rec, &m, verts, indices, tex));
    }
    let Some(shape) = brush::get_shape(rec, &brush::Solve) else {
        return false;
    };
    if !shape.is_valid() {
        return false;
    }
    let convex = brush::brush_has_geometry(rec);
    let tint = rec.get("tint").filter(|v| v.truthy()).or(rec.get("colour"));
    // A glowing Glow brush (`CLASS_GLOW`, `draw_glow_brushes`): the lit
    // pass in its overbright colour `min(colour * glow_intensity, 10)`
    // (`RenderTable.glow_colour`), so the lamps and ambient still shade it
    // (Advanced takes what is over 1 as emission). An emissive one (neon)
    // is drawn with no lamps.
    let glow = rec.get("shader").and_then(fio_json::Value::as_str) == Some("Glow")
        && !rec.get("glow_off").is_some_and(fio_json::Value::truthy);
    let neon = glow && rec.get("emissive").is_some_and(fio_json::Value::truthy);
    let textured = !glow && faces::wears_texture(rec);
    let mut col = if textured {
        texture_tint(rec)
    } else {
        normalize_color(tint)
    };
    if glow {
        let base = match tint.and_then(fio_json::Value::as_array) {
            Some(a) if a.len() >= 3 => normalize_color(tint),
            _ => [1.0; 3],
        };
        let k = match rec.get("glow_intensity") {
            Some(fio_json::Value::Str(s)) => s.trim().parse().unwrap_or(10.0),
            Some(v) => v.as_f64().unwrap_or(10.0),
            None => 10.0,
        } as f32;
        col = [0, 1, 2].map(|i| (base[i] * k).min(10.0));
    }
    let vec = |k: &str| match rec.get(k) {
        Some(fio_json::Value::Array(a)) if a.len() >= 3 => {
            [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(0.0))
        }
        _ => [0.0; 3],
    };
    let (pos, size) = (vec("pos"), vec("size"));
    let mut drawn = false;
    for face in shape.faces() {
        if face.indices.len() < 3 {
            continue;
        }
        let mat = if convex {
            faces::plane_material(rec, face.record)
        } else {
            faces::box_material(rec, face.tag_str().unwrap_or(""))
        };
        let name = mat.texture.as_str();
        let stem = faces::texture_stem(name);
        if stem == "caulk" {
            continue;
        }
        let nodraw = faces::is_nodraw_texture(name);
        // (Nodraw is its picture while editing, whatever the rest is.)
        let textured = textured || (nodraw && !glow);
        if !nodraw && faces::is_tool_texture(name) {
            continue;
        }
        let mirror = faces::is_mirror_texture(name);
        let bits = if nodraw {
            FACE_NODRAW
        } else if mirror {
            FACE_MIRROR
        } else if neon {
            FACE_NEON
        } else {
            0.0
        };
        let col = if mirror {
            MIRROR_GLASS
        } else if nodraw && textured {
            [1.0; 3]
        } else {
            col
        };
        let (layer, px) = match (&mut tex, textured) {
            (Some(f), true) if !mirror => f(name),
            _ => (0, UNLOADED_SIZE),
        };
        let px = (px.0.max(1) as f64, px.1.max(1) as f64);
        let pts: Vec<fio_math::DVec3> = face
            .indices
            .iter()
            .map(|&i| shape.mesh.verts[i as usize])
            .collect();
        let n = [
            face.normal.x as f32,
            face.normal.y as f32,
            face.normal.z as f32,
        ];
        let first = verts.len() as u32;
        let uvs = face_uvs(convex, (pos, size), &face, &pts, &mat, px);
        // The face's tangent frame, from the UVs it is drawn with (so it
        // follows a turned, scaled or shifted texture); only a textured
        // face can have maps.
        let axes = if textured && !mirror {
            let corners: Vec<[f64; 3]> = pts.iter().map(|p| [p.x, p.y, p.z]).collect();
            crate::hd_material::pack_axes(crate::hd_material::face_axes(&corners, &uvs))
        } else {
            [0.0; 3]
        };
        for (p, uv) in pts.iter().zip(&uvs) {
            verts.push([
                p.x as f32,
                p.y as f32,
                p.z as f32,
                n[0],
                n[1],
                n[2],
                col[0],
                col[1],
                col[2],
                bits,
                uv[0] as f32,
                uv[1] as f32,
                layer as f32,
                axes[0],
                axes[1],
                axes[2],
            ]);
        }
        for t in 1..face.indices.len() as u32 - 1 {
            indices.extend([first, first + t, first + t + 1]);
        }
        drawn = true;
    }
    drawn
}

/// `brush_mesh` for the Solid Lit display: every brush but the see-through
/// and editor-only ones -- water, nodraw and caulk faces included -- in its
/// colour (`RenderTable.colour`), no textures.
pub fn solid_mesh(
    rec: &fio_json::Map,
    flags: u16,
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
) -> bool {
    use crate::brush_shapes::{kind, Kind};
    let shader = rec.get("shader").and_then(fio_json::Value::as_str);
    if shader == Some("Glow") {
        return brush_mesh(rec, flags, verts, indices, None);
    }
    if kind(rec, flags) != Some(Kind::Body) || shader == Some("Glass") {
        return false;
    }
    let Some(shape) = brush::get_shape(rec, &brush::Solve).filter(|s| s.is_valid()) else {
        return false;
    };
    let col = normalize_color(rec.get("tint").filter(|v| v.truthy()).or(rec.get("colour")));
    let from = indices.len();
    for face in shape.faces().filter(|f| f.indices.len() >= 3) {
        let n = [
            face.normal.x as f32,
            face.normal.y as f32,
            face.normal.z as f32,
        ];
        let first = verts.len() as u32;
        for &i in face.indices {
            let p = shape.mesh.verts[i as usize];
            let mut v = [0.0; 16];
            v[..3].copy_from_slice(&[p.x as f32, p.y as f32, p.z as f32]);
            v[3..6].copy_from_slice(&n);
            v[6..9].copy_from_slice(&col);
            verts.push(v);
        }
        for t in 1..face.indices.len() as u32 - 1 {
            indices.extend([first, first + t, first + t + 1]);
        }
    }
    indices.len() > from
}

pub fn build_mesh(world: &World) -> Mesh {
    let mut m = Mesh {
        vertices: vec![],
        indices: vec![],
        brushes_total: world.brushes.len(),
        brushes_drawn: 0,
        bounds: ([f64::MAX; 3], [f64::MIN; 3]),
    };
    for (row, rec) in world.brushes.records.iter().enumerate() {
        if brush_mesh(
            rec,
            world.brushes.flags[row],
            &mut m.vertices,
            &mut m.indices,
            None,
        ) {
            m.brushes_drawn += 1;
        }
    }
    m.grow_bounds_from_vertices();
    m
}

impl Mesh {
    pub fn empty() -> Mesh {
        Mesh {
            vertices: vec![],
            indices: vec![],
            brushes_total: 0,
            brushes_drawn: 0,
            bounds: ([f64::MAX; 3], [f64::MIN; 3]),
        }
    }
    pub fn grow_bounds_from_vertices(&mut self) {
        for v in &self.vertices {
            for k in 0..3 {
                self.bounds.0[k] = self.bounds.0[k].min(v[k] as f64);
                self.bounds.1[k] = self.bounds.1[k].max(v[k] as f64);
            }
        }
    }
}

#[cfg(test)]
mod tint_tests {
    use super::*;

    /// A box's colour as drawn, for a texture and colour keys.
    fn drawn(texture: &str, keys: &str) -> [f32; 3] {
        let faces = ["north", "south", "east", "west", "top", "down"]
            .map(|f| format!(r#""{f}": "{texture}""#))
            .join(",");
        let text =
            format!(r#"{{"pos": [0,0,0], "size": [64,64,64], "textures": {{{faces}}}{keys}}}"#);
        let fio_json::Value::Object(rec) = fio_json::parse_bytes(text.as_bytes()).unwrap() else {
            panic!()
        };
        let (mut v, mut i) = (Vec::new(), Vec::new());
        assert!(brush_mesh(&rec, 0, &mut v, &mut i, None));
        [v[0][6], v[0][7], v[0][8]]
    }

    #[test]
    fn a_colour_tints_the_textures() {
        assert_eq!(drawn("brick.jpg", ""), [1.0; 3]);
        assert_eq!(
            drawn("brick.jpg", r#", "colour": [0.8, 0.8, 0.8]"#),
            [1.0; 3],
            "the default"
        );
        assert_eq!(
            drawn("brick.jpg", r#", "colour": [0.25, 0.5, 1.0]"#),
            [0.25, 0.5, 1.0]
        );
        assert_eq!(
            drawn("brick.jpg", r#", "colour": [1, 0, 0], "tint": [0, 255, 0]"#),
            [0.0, 1.0, 0.0]
        );
        assert_eq!(
            drawn("tools/nodraw.jpg", r#", "colour": [1, 0, 0]"#),
            [1.0; 3]
        );
        assert_eq!(
            drawn("default.png", r#", "colour": [0.8, 0.8, 0.8]"#),
            [0.8; 3],
            "a plain brush is its colour"
        );
    }
}
