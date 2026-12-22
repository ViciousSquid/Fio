//! glTF models (`.glb`, `.gltf`) for the renderers: `engine/glb_loader.py`'s
//! `GLB._build_gl_buffers` and the draw groups the model pass makes of them
//! (`ResourcesMixin._model_draw_groups`, HD_High's
//! `core_ext.model_draw_groups`). The file is parsed by
//! `fio_format::gltf` (shared with model collision).
//!
//! The result is the same [`Mesh`] an OBJ gives: vertices laid out in draw
//! order, one draw group per primitive (a GLB group is a primitive, not a
//! material), the groups sorted opaque first (a stable sort), each vertex
//! carrying its group's index. A primitive without normals is flat shaded,
//! as glTF requires and Python does. Every GLB material gives Advanced its
//! own surface (`roughnessFactor`, `metallicFactor`); its `emissiveFactor`
//! is the emission of both renderers.
//!
//! Deviations from Python (owner-approved improvements):
//! * Textures: an embedded image (a buffer view) or a `data:image/...`
//!   URI is decoded and drawn; Python drew such a group white (its
//!   renderer looked the marker up as a texture name). An image file is
//!   looked for beside the model first (glTF URIs are relative to the
//!   file, and percent-encoded), then where Python looks.
//! * Texture coordinates: glTF's v runs down the image; it is turned into
//!   OBJ's convention (v up) that the model shader expects, so a GLB's
//!   texture is drawn the right way up (Python drew it flipped).
//! * Modes: triangle strips and fans are drawn as the triangles they mean,
//!   and points and lines are not drawn as triangles (Python drew every
//!   primitive's vertices as a triangle list).
//! * `.gltf` files load as `.glb` ones do (Python's renderer refused them).
//!
//! None of these changes the shipped models (triangle lists, untextured).

use std::sync::Arc;

use fio_format::gltf::{self, Gltf, TextureRef};

use crate::model_obj::{self, AssetSource, DrawGroup, Embedded, Mesh, ModelVertex, TexRef};

/// Whether `path` is a glTF model (by its extension).
pub fn is_gltf(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".glb") || lower.ends_with(".gltf")
}

/// The assets folder a project path belongs to (`asset_root`): `assets`,
/// or a plugin's `plugins/<name>/assets`.
fn asset_root(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["assets", _, ..] => Some("assets".into()),
        ["plugins", name, "assets", _, ..] => Some(format!("plugins/{name}/assets")),
        _ => None,
    }
}

/// `%XX` escapes decoded (a URI reference's path); the text as it is when
/// an escape is malformed or decodes to something not UTF-8.
fn percent_decode(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            match hex {
                Some(v) => {
                    out.push(v);
                    i += 3;
                    continue;
                }
                None => return text.to_string(),
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// `companion_path(model, name)`: `name` beside the model, confined to the
/// model's assets folder; None when refused.
pub fn companion(model: &str, name: &str) -> Option<String> {
    let root = asset_root(model)?;
    let dir = model.rfind('/').map_or("", |i| &model[..i]);
    let path = model_obj::join_confined(&[dir, name])?;
    (path.starts_with(&root) && path.as_bytes().get(root.len()) == Some(&b'/')).then_some(path)
}

/// A model's external buffers, read through an [`AssetSource`].
struct Neighbours<'a> {
    src: &'a mut dyn AssetSource,
    model: &'a str,
}

impl gltf::External for Neighbours<'_> {
    fn resolve(&mut self, uri: &str) -> Option<String> {
        companion(self.model, &percent_decode(uri))
    }
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        self.src.bytes(path)
    }
}

/// Parse the model at project path `path` (its bytes `data`), reading the
/// buffers it names beside it through `src`.
pub fn parse(src: &mut dyn AssetSource, path: &str, data: &[u8]) -> Option<Gltf> {
    gltf::load(data, path, &mut Neighbours { src, model: path }).ok()
}

/// `base64.b64decode` of a `data:<mime>;base64,` URI's payload.
pub fn data_uri_bytes(uri: &str) -> Option<Vec<u8>> {
    let (head, payload) = uri.strip_prefix("data:")?.split_once(',')?;
    head.ends_with(";base64")
        .then(|| gltf::base64_decode(payload).ok())?
}

/// Each material's base colour texture (by material index), resolved: an
/// image inside the file as its bytes, a file name as the OBJ path resolves
/// one (beside the model first).
pub fn textures(src: &mut dyn AssetSource, path: &str, g: &Gltf) -> Vec<Option<TexRef>> {
    let dir = path.rfind('/').map_or("", |i| &path[..i]);
    g.materials
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let embedded = |key: String, bytes: Vec<u8>, name: String| TexRef {
                direct: None,
                name,
                embedded: Some(Embedded {
                    key,
                    bytes: Arc::from(bytes),
                }),
            };
            match m.texture.as_ref()? {
                TextureRef::Embedded { view, mime } => {
                    let bytes = g.view_bytes(*view)?.to_vec();
                    Some(embedded(
                        format!("{path}#view{view}"),
                        bytes,
                        format!("__glb_embedded__{view}__{mime}"),
                    ))
                }
                TextureRef::Uri(uri) if uri.starts_with("data:") => Some(embedded(
                    format!("{path}#material{i}"),
                    data_uri_bytes(uri)?,
                    format!("{path}#material{i}"),
                )),
                TextureRef::Uri(uri) => {
                    Some(model_obj::resolve_texture(src, dir, &percent_decode(uri)))
                }
            }
        })
        .collect()
}

/// A primitive's draw order as a triangle list (indices into its
/// vertices), by its mode; None for points and lines, which are not drawn.
fn triangle_list(mode: i64, indices: Option<&[i64]>, vertices: usize) -> Option<Option<Vec<i64>>> {
    let seq =
        || -> Vec<i64> { indices.map_or_else(|| (0..vertices as i64).collect(), <[i64]>::to_vec) };
    match mode {
        gltf::MODE_POINTS | gltf::MODE_LINES | gltf::MODE_LINE_LOOP | gltf::MODE_LINE_STRIP => None,
        gltf::MODE_TRIANGLE_STRIP => {
            let s = seq();
            let mut out = Vec::with_capacity(s.len().saturating_sub(2) * 3);
            for i in 0..s.len().saturating_sub(2) {
                // Every other triangle swaps its first two corners, so all
                // keep the strip's winding.
                if i % 2 == 0 {
                    out.extend([s[i], s[i + 1], s[i + 2]]);
                } else {
                    out.extend([s[i + 1], s[i], s[i + 2]]);
                }
            }
            Some(Some(out))
        }
        gltf::MODE_TRIANGLE_FAN => {
            let s = seq();
            let mut out = Vec::with_capacity(s.len().saturating_sub(2) * 3);
            for i in 1..s.len().saturating_sub(1) {
                out.extend([s[0], s[i], s[i + 1]]);
            }
            Some(Some(out))
        }
        // Triangles, and modes glTF does not define (drawn as triangles,
        // as Python draws every primitive).
        _ => Some(indices.map(<[i64]>::to_vec)),
    }
}

/// `GLB._build_gl_buffers` + `_model_draw_groups`: `textures` is
/// [`textures`]' result (one entry per material).
pub fn build_mesh(g: &Gltf, textures: &[Option<TexRef>]) -> Mesh {
    // Per primitive: its corners in draw order and its group.
    let mut groups: Vec<(DrawGroup, Vec<ModelVertex>)> = Vec::new();
    for prim in g.primitives() {
        let Some(mut idx) = triangle_list(prim.mode, prim.indices.as_deref(), prim.positions.len())
        else {
            continue;
        };
        let mut pos = prim.positions.clone();
        let mut normals: Option<Vec<[f32; 3]>> =
            prim.normals.as_ref().filter(|n| n.comps >= 3).map(|n| {
                (0..n.rows())
                    .map(|r| [n.f32_at(r, 0), n.f32_at(r, 1), n.f32_at(r, 2)])
                    .collect()
            });
        let mut uvs: Option<Vec<[f32; 2]>> = prim.uvs.as_ref().filter(|u| u.comps >= 2).map(|u| {
            (0..u.rows())
                .map(|r| [u.f32_at(r, 0), u.f32_at(r, 1)])
                .collect()
        });
        let triangles = matches!(
            prim.mode,
            gltf::MODE_TRIANGLES | gltf::MODE_TRIANGLE_STRIP | gltf::MODE_TRIANGLE_FAN
        );
        if normals.is_none() && triangles {
            match idx.take() {
                // Its corners are unshared already: each its triangle's normal.
                None => normals = Some(gltf::flat_normals(&pos)),
                // `flat_shaded`: every corner its own vertex.
                Some(tri) => {
                    let tri = &tri[..tri.len() - tri.len() % 3];
                    let corners: Vec<[f32; 3]> = tri.iter().map(|&i| pos[i as usize]).collect();
                    uvs = uvs
                        .filter(|u| u.len() >= pos.len())
                        .map(|u| tri.iter().map(|&i| u[i as usize]).collect());
                    normals = Some(gltf::flat_normals(&corners));
                    pos = corners;
                }
            }
        }
        if pos.is_empty() {
            continue;
        }
        // The interleaved block: normal (0, 1, 0) and uv (0, 0) where the
        // file has none for a vertex.
        let vertex = |i: usize| -> ModelVertex {
            let mut v = ModelVertex {
                pos: pos[i],
                normal: [0.0, 1.0, 0.0],
                ..Default::default()
            };
            if let Some(n) = normals.as_ref().and_then(|n| n.get(i)) {
                v.normal = *n;
            }
            if let Some(t) = uvs.as_ref().and_then(|u| u.get(i)) {
                // glTF's v down the image to OBJ's v up.
                v.uv = [t[0], 1.0 - t[1]];
            }
            v
        };
        let corners: Vec<ModelVertex> = match &idx {
            Some(tri) => tri[..tri.len() - tri.len() % 3]
                .iter()
                .map(|&i| vertex(i as usize))
                .collect(),
            None => (0..pos.len() - pos.len() % 3).map(vertex).collect(),
        };
        if corners.is_empty() {
            continue;
        }
        let name = prim.material.as_deref().unwrap_or("default");
        let found = g.materials.iter().rposition(|m| m.name == name);
        let group = match found {
            Some(i) => {
                let m = &g.materials[i];
                let e = m.emissive.map(|c| c as f32);
                DrawGroup {
                    start: 0,
                    count: corners.len() as u32,
                    alpha: m.alpha as f32,
                    colour: m.color.map(|c| c as f32),
                    texture: textures.get(i).cloned().flatten(),
                    emissive: e,
                    hd_emissive: e,
                    surface: Some([m.roughness as f32, m.metallic as f32]),
                }
            }
            None => DrawGroup {
                start: 0,
                count: corners.len() as u32,
                alpha: 1.0,
                colour: [0.8; 3],
                texture: None,
                emissive: [0.0; 3],
                hd_emissive: [0.0; 3],
                surface: None,
            },
        };
        groups.push((group, corners));
    }
    // Opaque groups establish depth before the clear ones (a stable sort).
    groups.sort_by_key(|(g, _)| g.alpha < 1.0);
    let mut vertices = Vec::with_capacity(groups.iter().map(|(_, c)| c.len()).sum());
    let mut out = Vec::with_capacity(groups.len());
    let mut opaque_end = 0;
    for (index, (mut group, corners)) in groups.into_iter().enumerate() {
        group.start = vertices.len() as u32;
        vertices.extend(corners.into_iter().map(|mut v| {
            v.group = index as u32;
            v
        }));
        if group.alpha >= 1.0 {
            opaque_end = vertices.len() as u32;
        }
        out.push(group);
    }
    Mesh {
        vertices,
        groups: out,
        opaque_end,
    }
}

/// `GLB(path)` and its draw groups, read through `src` (tests, tools).
pub fn load_glb(src: &mut dyn AssetSource, path: &str) -> Option<Mesh> {
    let data = src.bytes(path)?;
    let g = parse(src, path, &data)?;
    let tex = textures(src, path, &g);
    let mesh = build_mesh(&g, &tex);
    (!mesh.vertices.is_empty()).then_some(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Files(Vec<(String, Vec<u8>)>);
    impl AssetSource for Files {
        fn bytes(&mut self, rel: &str) -> Option<Vec<u8>> {
            self.0
                .iter()
                .find(|(p, _)| p == rel)
                .map(|(_, b)| b.clone())
        }
        fn exists(&mut self, rel: &str) -> bool {
            self.0.iter().any(|(p, _)| p == rel)
        }
        fn list(&mut self, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    fn f32s(v: &[f32]) -> String {
        let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
        base64(&bytes)
    }

    fn base64(b: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in b.chunks(3) {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &v)| n | (v as u32) << (16 - 8 * i));
            for k in 0..4 {
                out.push(if k <= c.len() {
                    A[(n >> (18 - 6 * k) & 63) as usize] as char
                } else {
                    '='
                });
            }
        }
        out
    }

    /// A quad as two triangles sharing corners (indexed, no normals), one
    /// clear material and one opaque, and a strip.
    fn model() -> String {
        let pos = f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
        let idx = base64(&[
            0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0,
        ]);
        let uv = f32s(&[0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]);
        format!(
            r#"{{"buffers":[{{"uri":"data:application/octet-stream;base64,{pos}","byteLength":48}},
                {{"uri":"data:application/octet-stream;base64,{idx}","byteLength":24}},
                {{"uri":"data:application/octet-stream;base64,{uv}","byteLength":32}}],
              "bufferViews":[{{"buffer":0,"byteLength":48}},{{"buffer":1,"byteLength":24}},{{"buffer":2,"byteLength":32}}],
              "accessors":[{{"bufferView":0,"count":4,"type":"VEC3"}},
                           {{"bufferView":1,"componentType":5125,"count":6,"type":"SCALAR"}},
                           {{"bufferView":2,"count":4,"type":"VEC2"}}],
              "images":[{{"uri":"wood%20grain.png"}}],"textures":[{{"source":0}}],
              "materials":[{{"name":"glass","pbrMetallicRoughness":{{"baseColorFactor":[1,1,1,0.25]}}}},
                           {{"name":"wood","emissiveFactor":[0.5,0,0],
                             "pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"roughnessFactor":0.7,"metallicFactor":0.1}}}}],
              "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":2}},"indices":1,"material":0}},
                                        {{"attributes":{{"POSITION":0,"TEXCOORD_0":2}},"indices":1,"material":1}},
                                        {{"attributes":{{"POSITION":0}},"mode":5}},
                                        {{"attributes":{{"POSITION":0}},"mode":1}}]}}]}}"#
        )
    }

    #[test]
    fn groups_go_opaque_first_flat_shaded_with_their_materials() {
        let mut files = Files(vec![
            ("assets/models/m/q.gltf".into(), model().into_bytes()),
            ("assets/models/m/wood grain.png".into(), Vec::new()),
        ]);
        let mesh = load_glb(&mut files, "assets/models/m/q.gltf").unwrap();
        // wood (opaque), the strip (default material), then glass (clear);
        // the lines draw nothing.
        assert_eq!(mesh.groups.len(), 3);
        let (wood, strip, glass) = (&mesh.groups[0], &mesh.groups[1], &mesh.groups[2]);
        assert_eq!(
            (
                wood.start,
                wood.count,
                strip.start,
                strip.count,
                glass.start,
                glass.count
            ),
            (0, 6, 6, 6, 12, 6)
        );
        assert_eq!(mesh.opaque_end, 12);
        assert_eq!(wood.surface, Some([0.7, 0.1]));
        assert_eq!(
            (wood.emissive, wood.hd_emissive),
            ([0.5, 0.0, 0.0], [0.5, 0.0, 0.0])
        );
        assert_eq!(
            wood.texture.as_ref().unwrap().direct.as_deref(),
            Some("assets/models/m/wood grain.png")
        );
        assert_eq!((strip.colour, strip.surface), ([0.8; 3], None));
        assert_eq!((glass.alpha, glass.surface), (0.25, Some([0.5, 0.0])));
        // Flat shaded: the quad's corners unshared, each facing its
        // triangle's way ((1,0,0) x (1,0,1) points down).
        assert_eq!(mesh.vertices[0].normal, [0.0, -1.0, 0.0]);
        assert_eq!(mesh.vertices[3].pos, [0.0, 0.0, 0.0]);
        // glTF's uv (1, 1) at the third corner becomes OBJ's (1, 0).
        assert_eq!(mesh.vertices[2].uv, [1.0, 0.0]);
        // The strip's second triangle keeps the winding: (2, 1, 3).
        assert_eq!(mesh.vertices[9].pos, [1.0, 0.0, 1.0]);
        assert_eq!(mesh.vertices[10].pos, [1.0, 0.0, 0.0]);
        assert!(mesh.vertices[6..12].iter().all(|v| v.group == 1));
    }

    #[test]
    fn companions_stay_in_the_model_assets_folder() {
        assert_eq!(
            companion("assets/models/a/x.glb", "t.bin").as_deref(),
            Some("assets/models/a/t.bin")
        );
        assert_eq!(
            companion("assets/models/x.glb", "../textures/t.png").as_deref(),
            Some("assets/textures/t.png")
        );
        assert_eq!(companion("assets/models/x.glb", "../../maps/x.json"), None);
        assert_eq!(
            companion(
                "plugins/p/assets/models/x.glb",
                "../../../../q/assets/t.bin"
            ),
            None
        );
        assert_eq!(percent_decode("a%20b%2Fc.png"), "a b/c.png");
        assert_eq!(percent_decode("bad%zz"), "bad%zz");
        assert_eq!(
            data_uri_bytes("data:image/png;base64,QUJD").as_deref(),
            Some(&b"ABC"[..])
        );
    }

    /// Every shipped GLB loads and draws something.
    #[test]
    fn shipped_glbs_load() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut assets = fio_sim::assets::Assets::new(&root);
        for name in [
            "reel_mainframe_tall",
            "reel_mainframe_wide",
            "tape_reel_blue",
            "tape_reel_cream",
            "tape_reel_orange",
        ] {
            let path = format!("assets/models/{name}.glb");
            let mesh = load_glb(&mut assets, &path).unwrap_or_else(|| panic!("{path}"));
            assert!(mesh.vertices.len() > 1000, "{path}");
            assert!(mesh.groups.iter().all(|g| g.surface.is_some()), "{path}");
        }
    }
}
