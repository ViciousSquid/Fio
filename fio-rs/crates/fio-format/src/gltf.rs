//! glTF 2.0 models (`.glb`, and `.gltf` with its buffers): a port of
//! `engine/glb_loader.py`'s `GLBLoader` (`load_bytes`, `_parse_glb`,
//! `_resolve_buffers`, `_parse_materials`, `_resolve_texture`,
//! `_parse_meshes`, `_parse_primitive`, `_read_accessor`,
//! `_apply_scale_tag`, `_vertex_array`, `_triangle_array`) and of its
//! `flat_shaded` / `flat_normals`.
//!
//! Pure parsing: finding the file and reading the buffers it names beside
//! it is the caller's ([`External`]). The renderer (`fio-app::model_glb`)
//! and model collision (`fio-physics::model_mesh`) both read models through
//! this.
//!
//! Precision as Python's: float accessors decode to `f32`, integer ones to
//! `i32`, indices to `i64`; `fio_scale` multiplies positions in `f32`; flat
//! normals are worked out in `f64` from the `f32` corners and stored as
//! `f32`.
//!
//! Python's limits are kept: a file or the external buffers over
//! [`MAX_GLB_FILE_BYTES`] are refused, and every accessor read is charged
//! against a decode budget (so many primitives naming one huge accessor
//! cannot turn a small file into gigabytes).
//!
//! Deviations (owner-approved improvements): a buffer given as an
//! `application/gltf-buffer` data URI is decoded as the
//! `application/octet-stream` one is (Python left it empty). A document
//! whose top-level lists have the wrong JSON type is refused or read as
//! empty where Python would have iterated a string or a dict's keys.

use fio_json::Value;

/// `MAX_GLB_FILE_BYTES`: a `.glb` (or one external buffer, or all of them
/// together) larger than this is refused.
pub const MAX_GLB_FILE_BYTES: usize = 256 * 1024 * 1024;
/// `MAX_DECODED_BYTES`: most bytes of accessor data one model may decode to.
pub const MAX_DECODED_BYTES: usize = 1024 * 1024 * 1024;
/// The most materials of a model, and the most primitives (Rust only): each
/// is a draw of its own, and is looked for by name.
pub const MAX_MATERIALS: usize = 10_000;
const MAX_PRIMITIVES: usize = 65_536;

const MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

/// glTF primitive modes.
pub const MODE_POINTS: i64 = 0;
pub const MODE_LINES: i64 = 1;
pub const MODE_LINE_LOOP: i64 = 2;
pub const MODE_LINE_STRIP: i64 = 3;
pub const MODE_TRIANGLES: i64 = 4;
pub const MODE_TRIANGLE_STRIP: i64 = 5;
pub const MODE_TRIANGLE_FAN: i64 = 6;

/// Where a model's external buffers come from (`companion_path` +
/// `_read_bounded` / the asset reader in Python).
pub trait External {
    /// The file a buffer `uri` names (a relative reference, already free of
    /// schemes and drive letters), confined to the model's assets folder;
    /// None when refused.
    fn resolve(&mut self, uri: &str) -> Option<String>;
    /// That file's bytes; None when it is missing or unreadable.
    fn read(&mut self, path: &str) -> Option<Vec<u8>>;
}

/// A model read on its own: external buffers read as empty (their
/// primitives have no geometry).
pub struct NoExternal;

/// `%XX` escapes decoded (a URI reference's path); the text as it is when
/// an escape is malformed or decodes to something not UTF-8.
pub fn percent_decode(text: &str) -> String {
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

impl External for NoExternal {
    fn resolve(&mut self, _uri: &str) -> Option<String> {
        None
    }
    fn read(&mut self, _path: &str) -> Option<Vec<u8>> {
        None
    }
}

/// An accessor's decoded rows (`(count, comps)`, row-major): float data as
/// `float32`, integer data as `int32` (`astype(np.int32)`).
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    F32(Vec<f32>),
    I32(Vec<i32>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Accessor {
    /// Components per row (`VEC3`: 3).
    pub comps: usize,
    pub data: Data,
}

impl Accessor {
    pub fn rows(&self) -> usize {
        let n = match &self.data {
            Data::F32(v) => v.len(),
            Data::I32(v) => v.len(),
        };
        n / self.comps.max(1)
    }

    /// Component `c` of row `r` as `float32` (an integer one cast as NumPy
    /// casts `int32` to `float32`).
    pub fn f32_at(&self, r: usize, c: usize) -> f32 {
        let i = r * self.comps + c;
        match &self.data {
            Data::F32(v) => v[i],
            Data::I32(v) => v[i] as f32,
        }
    }
}

/// A material's texture as `_resolve_texture` gives it: the image's URI
/// (a file name, or a data URI), or the buffer view an embedded image is
/// in (Python's `__glb_embedded__{view}__{mime}` marker).
#[derive(Clone, Debug, PartialEq)]
pub enum TextureRef {
    Uri(String),
    Embedded { view: usize, mime: String },
}

/// One material (`_parse_materials`' dict), its factors coerced to finite
/// numbers of the right length.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub color: [f64; 3],
    pub metallic: f64,
    pub roughness: f64,
    pub emissive: [f64; 3],
    pub alpha: f64,
    pub double_sided: bool,
    pub texture: Option<TextureRef>,
    pub normal_texture: Option<TextureRef>,
    pub metallic_roughness_texture: Option<TextureRef>,
    pub emissive_texture: Option<TextureRef>,
    pub occlusion_texture: Option<TextureRef>,
}

/// One primitive (`_parse_primitive`'s dict, the attributes the renderer
/// and collision read).
#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    /// POSITION, scaled by `fio_scale`.
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Accessor>,
    pub uvs: Option<Accessor>,
    /// Every one in `0..positions.len()` (a primitive with one out of
    /// range is dropped).
    pub indices: Option<Vec<i64>>,
    /// The name `_parse_materials` gave the material it names.
    pub material: Option<String>,
    /// glTF's mode (`MODE_*`); -1 for a value that is no integer.
    pub mode: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub name: String,
    pub primitives: Vec<Primitive>,
}

/// One buffer view's place: its buffer and byte range (clamped to it).
#[derive(Clone, Debug, PartialEq)]
struct View {
    buffer: usize,
    start: usize,
    end: usize,
}

/// A loaded model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gltf {
    /// `asset.extras.fio_scale` as applied (1 when absent or unusable).
    pub scale: f64,
    /// In file order; [`Gltf::material`] finds one by name as Python's dict
    /// does (a later material of the same name replaces an earlier one).
    pub materials: Vec<Material>,
    pub meshes: Vec<Mesh>,
    buffers: Vec<Vec<u8>>,
    views: Vec<Option<View>>,
}

impl Gltf {
    /// `loader.materials.get(name)`.
    pub fn material(&self, name: &str) -> Option<&Material> {
        self.materials.iter().rev().find(|m| m.name == name)
    }

    /// Every primitive, mesh by mesh (`_primitives`).
    pub fn primitives(&self) -> impl Iterator<Item = &Primitive> {
        self.meshes.iter().flat_map(|m| m.primitives.iter())
    }

    /// The bytes of an embedded image's buffer view.
    pub fn view_bytes(&self, view: usize) -> Option<&[u8]> {
        let v = self.views.get(view)?.as_ref()?;
        self.buffers.get(v.buffer)?.get(v.start..v.end)
    }

    /// `_vertex_array`: every primitive's positions, in order.
    pub fn vertex_array(&self) -> Vec<[f32; 3]> {
        self.primitives()
            .flat_map(|p| p.positions.iter().copied())
            .collect()
    }

    /// `_triangle_array`: each primitive's indices (or its vertices) in
    /// whole threes, offset by the vertices before it. The mode is not
    /// looked at, as in Python.
    pub fn triangle_array(&self) -> Vec<[i64; 3]> {
        let mut out = Vec::new();
        let mut base = 0i64;
        for p in self.primitives() {
            let n = p.positions.len() as i64;
            match &p.indices {
                Some(idx) => out.extend(
                    idx.chunks_exact(3)
                        .map(|t| [t[0] + base, t[1] + base, t[2] + base]),
                ),
                None => out
                    .extend((0..n / 3).map(|t| [3 * t + base, 3 * t + 1 + base, 3 * t + 2 + base])),
            }
            base += n;
        }
        out
    }
}

/// `GLBLoader.load_bytes(data, source)`: a `.gltf` (by `source`'s
/// extension) is its JSON, anything else a GLB container. The error is
/// Python's parse-error text where there is one.
pub fn load(data: &[u8], source: &str, external: &mut dyn External) -> Result<Gltf, String> {
    let (doc, blob) = open(data, source)?;
    read(&doc, blob, data.len(), external)
}

/// The first half of [`load`]: the JSON document, and the buffer beside it
/// in a GLB.
pub fn open<'a>(data: &'a [u8], source: &str) -> Result<(Value, Option<&'a [u8]>), String> {
    if data.len() > MAX_GLB_FILE_BYTES {
        return Err("model file too large".into());
    }
    if source.to_lowercase().ends_with(".gltf") {
        let doc = fio_json::parse_bytes(data).map_err(|e| format!("{e:?}"))?;
        return Ok((doc, None));
    }
    parse_glb(data)
}

/// The second half of [`load`]: the model of a document of a file of `size`
/// bytes.
pub fn read(
    doc: &Value,
    blob: Option<&[u8]>,
    size: usize,
    external: &mut dyn External,
) -> Result<Gltf, String> {
    let budget = MAX_DECODED_BYTES.min((64 * 1024 * 1024usize).max(4 * size));
    if doc.as_object().is_none() {
        return Err("the glTF document is not a JSON object".into());
    }
    let mut p = Parser {
        doc,
        buffers: Vec::new(),
        budget,
    };
    p.resolve_buffers(blob, external)?;
    if list(doc, "materials").len() > MAX_MATERIALS {
        return Err(format!("a model has more than {MAX_MATERIALS} materials"));
    }
    let materials = p.parse_materials();
    let meshes = p.parse_meshes(&materials)?;
    let scale = scale_tag(doc)?;
    let mut g = Gltf {
        scale,
        materials,
        meshes,
        buffers: Vec::new(),
        views: Vec::new(),
    };
    if scale != 1.0 {
        let s = scale as f32;
        for m in &mut g.meshes {
            for prim in &mut m.primitives {
                for v in &mut prim.positions {
                    *v = [v[0] * s, v[1] * s, v[2] * s];
                }
            }
        }
    }
    g.views = list(doc, "bufferViews")
        .iter()
        .map(|bv| p.view(bv))
        .collect();
    g.buffers = p.buffers;
    Ok(g)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// `GLBChunk(data, offset)`: `(type, bytes)`.
fn chunk(data: &[u8], offset: usize) -> Result<(u32, &[u8]), String> {
    let (Some(len), Some(kind)) = (u32_at(data, offset), u32_at(data, offset + 4)) else {
        return Err("Chunk header too short".into());
    };
    let end = offset + 8 + len as usize;
    if end > data.len() {
        return Err(format!(
            "Chunk data extends beyond file ({end} > {})",
            data.len()
        ));
    }
    Ok((kind, &data[offset + 8..end]))
}

/// `_parse_glb`: the JSON chunk's document and the BIN chunk, if any.
fn parse_glb(data: &[u8]) -> Result<(Value, Option<&[u8]>), String> {
    if data.len() < 12 {
        return Err("GLB header too short (need 12 bytes)".into());
    }
    let magic = u32_at(data, 0).unwrap_or(0);
    if magic != MAGIC {
        return Err(format!(
            "Invalid GLB magic: 0x{magic:08X} (expected 0x46546C67)"
        ));
    }
    let length = u32_at(data, 8).unwrap_or(0) as usize;
    let (kind, json) = chunk(data, 12)?;
    if kind != CHUNK_JSON {
        return Err(format!("First chunk must be JSON, got 0x{kind:08X}"));
    }
    let text = std::str::from_utf8(json).map_err(|e| e.to_string())?;
    let doc = fio_json::parse(text).map_err(|e| format!("{e:?}"))?;
    let mut offset = 12 + 8 + json.len();
    if json.len() % 4 != 0 {
        offset += 4 - json.len() % 4;
    }
    let mut blob = None;
    if offset < length {
        let (kind, bytes) = chunk(data, offset)?;
        if kind == CHUNK_BIN {
            blob = Some(bytes);
        }
    }
    Ok((doc, blob))
}

/// `_non_negative_int(value)`.
fn non_negative(v: Option<&Value>) -> Option<usize> {
    match v {
        Some(Value::Int(i)) if *i >= 0 => usize::try_from(*i).ok(),
        _ => None,
    }
}

/// `x.get(key, 0)` through `_non_negative_int`: absent is 0.
fn or_zero(m: &Value, key: &str) -> Option<usize> {
    match m.get(key) {
        None => Some(0),
        v => non_negative(v),
    }
}

/// `_finite_float(value, default)`.
fn finite(v: Option<&Value>, default: f64) -> f64 {
    match v {
        Some(Value::Int(_) | Value::Float(_) | Value::BigInt(_)) => {
            let f = v.and_then(Value::as_f64).unwrap_or(f64::NAN);
            if f.is_finite() {
                f
            } else {
                default
            }
        }
        _ => default,
    }
}

/// `_finite_floats(value, default)`.
fn finites<const N: usize>(v: Option<&Value>, default: [f64; N]) -> [f64; N] {
    match v.and_then(Value::as_array) {
        Some(a) => std::array::from_fn(|i| finite(a.get(i), default[i])),
        None => default,
    }
}

/// A top-level list of the document (`json_data.get(key, [])`).
fn list<'a>(doc: &'a Value, key: &str) -> &'a [Value] {
    doc.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// `_apply_scale_tag`'s factor.
fn scale_tag(doc: &Value) -> Result<f64, String> {
    let asset = match doc.get("asset") {
        None => return Ok(1.0),
        Some(a @ Value::Object(_)) => a,
        // `{}.get('asset', {}).get(...)` on a non-dict raises.
        Some(_) => return Err("asset is not an object".into()),
    };
    let factor = match asset.get("extras") {
        Some(e @ Value::Object(_)) => finite(e.get("fio_scale").or(Some(&Value::Float(1.0))), 1.0),
        _ => 1.0,
    };
    Ok(if 0.0 < factor && factor < 1e6 {
        factor
    } else {
        1.0
    })
}

/// `base64.b64decode(text)` (non-strict: characters outside the alphabet
/// are skipped; bad padding is an error).
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut vals = Vec::with_capacity(text.len());
    let mut pad = 0usize;
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                continue;
            }
            _ => continue,
        };
        if pad > 0 {
            // Data after padding: Python stops at the padding.
            break;
        }
        vals.push(v);
    }
    if vals.len() % 4 == 1 || (vals.len() + pad) % 4 != 0 && vals.len() % 4 != 0 {
        return Err("Incorrect padding".into());
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for c in vals.chunks(4) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &v)| n | (v as u32) << (18 - 6 * i));
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..c.len() - 1]);
    }
    Ok(out)
}

struct Parser<'a> {
    doc: &'a Value,
    buffers: Vec<Vec<u8>>,
    budget: usize,
}

impl Parser<'_> {
    /// `_resolve_buffers`.
    fn resolve_buffers(
        &mut self,
        blob: Option<&[u8]>,
        external: &mut dyn External,
    ) -> Result<(), String> {
        let mut seen: Vec<(String, usize)> = Vec::new();
        let mut external_bytes = 0usize;
        let empty = Value::Null;
        for (i, buf) in list(self.doc, "buffers").iter().enumerate() {
            let buf = if buf.as_object().is_some() {
                buf
            } else {
                &empty
            };
            let uri = buf.get("uri").and_then(Value::as_str).unwrap_or("");
            let byte_length = non_negative(buf.get("byteLength")).unwrap_or(0);
            let data = if uri.is_empty() && i == 0 && blob.is_some() {
                let blob = blob.unwrap_or(&[]);
                blob[..byte_length.min(blob.len())].to_vec()
            } else if let Some(b64) = uri
                .strip_prefix("data:application/octet-stream;base64,")
                .or_else(|| uri.strip_prefix("data:application/gltf-buffer;base64,"))
            {
                base64_decode(b64)?
            } else if uri.is_empty()
                || uri.starts_with('/')
                || uri.starts_with('\\')
                || uri.contains(':')
            {
                // Not a relative reference (or an image data URI).
                Vec::new()
            } else {
                match external.resolve(uri) {
                    None => Vec::new(),
                    Some(path) => {
                        if let Some(&(_, at)) = seen.iter().find(|(p, _)| *p == path) {
                            // (Counted again: it is held again.)
                            external_bytes += self.buffers[at].len();
                            if external_bytes > MAX_GLB_FILE_BYTES {
                                return Err("one model buffer is named too often".into());
                            }
                            self.buffers[at].clone()
                        } else {
                            let data = external
                                .read(&path)
                                .filter(|d| d.len() <= MAX_GLB_FILE_BYTES)
                                .unwrap_or_default();
                            external_bytes += data.len();
                            if external_bytes > MAX_GLB_FILE_BYTES {
                                return Err(format!(
                                    "model buffers total more than {} MiB",
                                    MAX_GLB_FILE_BYTES >> 20
                                ));
                            }
                            seen.push((path, self.buffers.len()));
                            data
                        }
                    }
                }
            };
            self.buffers.push(data);
        }
        let total: usize = self.buffers.iter().map(Vec::len).sum();
        self.budget = MAX_DECODED_BYTES.min(self.budget.max(4 * total));
        Ok(())
    }

    /// `_parse_materials`.
    fn parse_materials(&self) -> Vec<Material> {
        let mut out = Vec::new();
        let empty = Value::Null;
        for (i, mat) in list(self.doc, "materials").iter().enumerate() {
            let mat = if mat.as_object().is_some() {
                mat
            } else {
                &empty
            };
            let name = mat
                .get("name")
                .and_then(Value::as_str)
                .map_or_else(|| format!("material_{i}"), str::to_string);
            let tex = |source: &Value, key: &str| -> Option<TextureRef> {
                match source.get(key) {
                    Some(info @ Value::Object(m)) if !m.is_empty() => {
                        self.resolve_texture(info.get("index"))
                    }
                    _ => None,
                }
            };
            let mut m = Material {
                name,
                color: [0.8; 3],
                metallic: 0.0,
                roughness: 0.5,
                emissive: [0.0; 3],
                alpha: 1.0,
                double_sided: mat.get("doubleSided") == Some(&Value::Bool(true)),
                texture: None,
                normal_texture: None,
                metallic_roughness_texture: None,
                emissive_texture: None,
                occlusion_texture: None,
            };
            if let Some(pbr @ Value::Object(pm)) = mat.get("pbrMetallicRoughness") {
                if !pm.is_empty() {
                    let base = finites(pbr.get("baseColorFactor"), [1.0; 4]);
                    m.color = [base[0], base[1], base[2]];
                    m.alpha = base[3].clamp(0.0, 1.0);
                    m.metallic = finite(pbr.get("metallicFactor"), 0.0);
                    m.roughness = finite(pbr.get("roughnessFactor"), 0.5);
                    m.texture = tex(pbr, "baseColorTexture");
                    m.metallic_roughness_texture = tex(pbr, "metallicRoughnessTexture");
                }
            }
            m.normal_texture = tex(mat, "normalTexture");
            m.emissive = finites(mat.get("emissiveFactor"), [0.0; 3]);
            m.emissive_texture = tex(mat, "emissiveTexture");
            m.occlusion_texture = tex(mat, "occlusionTexture");
            out.push(m);
        }
        out
    }

    /// `_resolve_texture(index)`.
    fn resolve_texture(&self, index: Option<&Value>) -> Option<TextureRef> {
        let tex = list(self.doc, "textures").get(non_negative(index)?)?;
        let img = list(self.doc, "images").get(non_negative(tex.get("source"))?)?;
        img.as_object()?;
        if let Some(uri) = img
            .get("uri")
            .and_then(Value::as_str)
            .filter(|u| !u.is_empty())
        {
            return Some(TextureRef::Uri(uri.to_string()));
        }
        let view = non_negative(img.get("bufferView"))?;
        (view < list(self.doc, "bufferViews").len()).then(|| TextureRef::Embedded {
            view,
            mime: img
                .get("mimeType")
                .and_then(Value::as_str)
                .unwrap_or("image/png")
                .to_string(),
        })
    }

    /// `_parse_meshes` / `_parse_primitive`.
    fn parse_meshes(&mut self, materials: &[Material]) -> Result<Vec<Mesh>, String> {
        let mut out = Vec::new();
        let mut count = 0;
        for (mesh_idx, mesh) in list(self.doc, "meshes").iter().enumerate() {
            if mesh.as_object().is_none() {
                return Err("mesh is not an object".into());
            }
            let name = match mesh.get("name") {
                Some(Value::Str(s)) => s.clone(),
                _ => format!("mesh_{mesh_idx}"),
            };
            let prims = match mesh.get("primitives") {
                None => &[][..],
                Some(Value::Array(a)) => a.as_slice(),
                Some(_) => return Err("primitives is not a list".into()),
            };
            count += prims.len();
            if count > MAX_PRIMITIVES {
                return Err(format!("a model has more than {MAX_PRIMITIVES} primitives"));
            }
            let mut primitives = Vec::new();
            for prim in prims {
                if let Some(p) = self.parse_primitive(prim, materials)? {
                    primitives.push(p);
                }
            }
            out.push(Mesh { name, primitives });
        }
        Ok(out)
    }

    fn parse_primitive(
        &mut self,
        prim: &Value,
        materials: &[Material],
    ) -> Result<Option<Primitive>, String> {
        if prim.as_object().is_none() {
            return Err("primitive is not an object".into());
        }
        let empty = Value::Object(Default::default());
        let attrs = match prim.get("attributes") {
            None => &empty,
            Some(a @ Value::Object(_)) => a,
            Some(_) => return Err("attributes is not an object".into()),
        };
        let Some(pos_idx) = attrs.get("POSITION").filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        let positions = match self.read_accessor(Some(pos_idx), false)? {
            Some(Read::Rows(a)) if a.comps == 3 && a.rows() > 0 => a,
            _ => return Ok(None),
        };
        let positions: Vec<[f32; 3]> = (0..positions.rows())
            .map(|r| {
                [
                    positions.f32_at(r, 0),
                    positions.f32_at(r, 1),
                    positions.f32_at(r, 2),
                ]
            })
            .collect();
        let rows = |r: Option<Read>| match r {
            Some(Read::Rows(a)) => Some(a),
            _ => None,
        };
        let normals = rows(self.read_accessor(attrs.get("NORMAL"), false)?);
        let uvs = rows(self.read_accessor(attrs.get("TEXCOORD_0"), false)?);
        // Read (and charged to the budget) as Python reads them; not kept.
        for key in ["COLOR_0", "TANGENT", "JOINTS_0", "WEIGHTS_0"] {
            self.read_accessor(attrs.get(key), false)?;
        }
        let mut indices = None;
        if let Some(i) = prim.get("indices") {
            if let Some(Read::Indices(idx)) = self.read_accessor(Some(i), true)? {
                let n = positions.len() as i64;
                if idx.iter().any(|&v| v < 0 || v >= n) {
                    // Past the vertex data: dropped, not drawn.
                    return Ok(None);
                }
                indices = Some(idx);
            }
        }
        let material = non_negative(prim.get("material"))
            .and_then(|i| materials.get(i))
            .map(|m| m.name.clone());
        let mode = match prim.get("mode") {
            None => MODE_TRIANGLES,
            Some(Value::Int(i)) => *i,
            Some(Value::Bool(b)) => *b as i64,
            Some(Value::Float(f)) if f.fract() == 0.0 && f.is_finite() => *f as i64,
            Some(_) => -1,
        };
        Ok(Some(Primitive {
            positions,
            normals,
            uvs,
            indices,
            material,
            mode,
        }))
    }

    /// A buffer view's place (for embedded images).
    fn view(&self, bv: &Value) -> Option<View> {
        let buffer = or_zero(bv, "buffer")?;
        let start = or_zero(bv, "byteOffset")?;
        let len = non_negative(bv.get("byteLength"))?;
        let data = self.buffers.get(buffer)?;
        let end = data.len().min(start.checked_add(len)?);
        (start <= end).then_some(View { buffer, start, end })
    }

    /// `_read_accessor(index, is_index)`. `Ok(None)` where Python returns
    /// None; an error where it raises (the decode budget spent).
    fn read_accessor(
        &mut self,
        index: Option<&Value>,
        is_index: bool,
    ) -> Result<Option<Read>, String> {
        let Some(idx) = non_negative(index) else {
            return Ok(None);
        };
        let Some(acc) = list(self.doc, "accessors").get(idx) else {
            return Ok(None);
        };
        if acc.as_object().is_none() {
            return Err("accessor is not an object".into());
        }
        let Some(bv) =
            non_negative(acc.get("bufferView")).and_then(|i| list(self.doc, "bufferViews").get(i))
        else {
            return Ok(None);
        };
        if bv.as_object().is_none() {
            return Err("buffer view is not an object".into());
        }
        let Some(buf) = or_zero(bv, "buffer").and_then(|i| self.buffers.get(i)) else {
            return Ok(None);
        };
        let (Some(bv_offset), Some(bv_length), Some(acc_offset), Some(count)) = (
            or_zero(bv, "byteOffset"),
            non_negative(bv.get("byteLength")),
            or_zero(acc, "byteOffset"),
            or_zero(acc, "count"),
        ) else {
            return Ok(None);
        };
        let byte_offset = bv_offset.saturating_add(acc_offset);
        // Unknown component types read as FLOAT.
        let (size, kind) = match acc
            .get("componentType")
            .and_then(Value::as_i64)
            .unwrap_or(5126)
        {
            5120 => (1, 'b'),
            5121 => (1, 'B'),
            5122 => (2, 'h'),
            5123 => (2, 'H'),
            5125 => (4, 'I'),
            _ => (4, 'f'),
        };
        let comps = match acc.get("type").and_then(Value::as_str).unwrap_or("SCALAR") {
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" | "MAT2" => 4,
            "MAT3" => 9,
            "MAT4" => 16,
            _ => 1,
        };
        let elem = comps * size;
        let stride = match or_zero(bv, "byteStride") {
            None => return Ok(None),
            Some(0) => elem,
            // Overlapping elements: invalid, and an amplifier.
            Some(s) if s < elem => return Ok(None),
            Some(s) => s,
        };
        let view_end = buf.len().min(bv_offset.saturating_add(bv_length));
        if view_end < byte_offset.saturating_add(elem) || count == 0 {
            return Ok(None);
        }
        let count = count.min((view_end - byte_offset - elem) / stride + 1);
        let decoded = count * comps * if is_index { 8 } else { 4 };
        if decoded > self.budget {
            return Err(format!(
                "model data decodes to more than its budget of {} MiB",
                MAX_DECODED_BYTES >> 20
            ));
        }
        self.budget -= decoded;
        let at = |i: usize, c: usize| byte_offset + i * stride + c * size;
        let int = |b: &[u8]| -> i64 {
            match kind {
                'b' => b[0] as i8 as i64,
                'B' => b[0] as i64,
                'h' => i16::from_le_bytes([b[0], b[1]]) as i64,
                'H' => u16::from_le_bytes([b[0], b[1]]) as i64,
                _ => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64,
            }
        };
        if is_index {
            // int64, so a large UNSIGNED_INT stays large (and out of range).
            let mut out = Vec::with_capacity(count * comps);
            for i in 0..count {
                for c in 0..comps {
                    let b = &buf[at(i, c)..at(i, c) + size];
                    out.push(if kind == 'f' {
                        f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64
                    } else {
                        int(b)
                    });
                }
            }
            return Ok(Some(Read::Indices(out)));
        }
        let data = if kind == 'f' {
            let mut out = Vec::with_capacity(count * comps);
            for i in 0..count {
                for c in 0..comps {
                    let b = &buf[at(i, c)..at(i, c) + 4];
                    out.push(f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                }
            }
            Data::F32(out)
        } else {
            // `astype(np.int32)`: UNSIGNED_INT data wraps.
            let mut out = Vec::with_capacity(count * comps);
            for i in 0..count {
                for c in 0..comps {
                    out.push(int(&buf[at(i, c)..at(i, c) + size]) as i32);
                }
            }
            Data::I32(out)
        };
        Ok(Some(Read::Rows(Accessor { comps, data })))
    }
}

enum Read {
    Rows(Accessor),
    Indices(Vec<i64>),
}

/// `flat_normals(corners)`: each corner its triangle's face normal (worked
/// out in `f64`); a degenerate triangle, and trailing corners short of a
/// whole one, keep (0, 1, 0).
pub fn flat_normals(corners: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0, 1.0, 0.0]; corners.len()];
    let whole = corners.len() - corners.len() % 3;
    for t in (0..whole).step_by(3) {
        let p = |k: usize| corners[t + k].map(|c| c as f64);
        let (a, b, c) = (p(0), p(1), p(2));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let face = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let length = (face[0] * face[0] + face[1] * face[1] + face[2] * face[2]).sqrt();
        let n = if length > 1e-12 {
            let l = length.max(1e-30);
            [face[0] / l, face[1] / l, face[2] / l]
        } else {
            [0.0, 1.0, 0.0]
        };
        let n = n.map(|c| c as f32);
        out[t..t + 3].fill(n);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GLB holding `json` and `bin`.
    pub(crate) fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut j = json.as_bytes().to_vec();
        while j.len() % 4 != 0 {
            j.push(b' ');
        }
        let mut b = bin.to_vec();
        while b.len() % 4 != 0 {
            b.push(0);
        }
        let total = 12 + 8 + j.len() + if b.is_empty() { 0 } else { 8 + b.len() };
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(j.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        out.extend_from_slice(&j);
        if !b.is_empty() {
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
            out.extend_from_slice(&b);
        }
        out
    }

    fn f32s(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    /// One triangle (positions), indexed by u16 [0, 1, 2], two materials,
    /// scaled by 2.
    fn triangle() -> Vec<u8> {
        let mut bin = f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        bin.extend([0u8, 0, 1, 0, 2, 0, 0, 0]);
        let json = r#"{"asset":{"version":"2.0","extras":{"fio_scale":2}},
            "buffers":[{"byteLength":44}],
            "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
                         {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],
            "materials":[{"name":"red","pbrMetallicRoughness":{"baseColorFactor":[1,0,0,0.5],"roughnessFactor":0.3}},
                         {"emissiveFactor":[1,"x"]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}]}"#;
        glb(json, &bin)
    }

    #[test]
    fn a_glb_triangle_loads_scaled_with_its_materials() {
        let g = load(&triangle(), "assets/models/t.glb", &mut NoExternal).unwrap();
        assert_eq!(g.scale, 2.0);
        let p = &g.meshes[0].primitives[0];
        assert_eq!(
            p.positions,
            [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]]
        );
        assert_eq!(p.indices.as_deref(), Some(&[0i64, 1, 2][..]));
        assert_eq!(p.material.as_deref(), Some("red"));
        assert_eq!(p.mode, MODE_TRIANGLES);
        let red = g.material("red").unwrap();
        assert_eq!(
            (red.color, red.alpha, red.roughness, red.metallic),
            ([1.0, 0.0, 0.0], 0.5, 0.3, 0.0)
        );
        // A material with no name and a bad factor component: its default.
        let m1 = g.material("material_1").unwrap();
        assert_eq!((m1.color, m1.emissive), ([0.8; 3], [1.0, 0.0, 0.0]));
        assert_eq!(g.triangle_array(), [[0, 1, 2]]);
        assert_eq!(g.vertex_array().len(), 3);
    }

    #[test]
    fn bad_files_are_refused_and_bad_primitives_dropped() {
        assert!(load(b"glTF", "x.glb", &mut NoExternal).is_err());
        assert!(load(&[0u8; 20], "x.glb", &mut NoExternal).is_err());
        // An index past the vertices: the primitive is dropped.
        let mut bin = f32s(&[0.0; 9]);
        bin.extend([0u8, 0, 1, 0, 9, 0, 0, 0]);
        let json = r#"{"buffers":[{"byteLength":44}],
            "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],
            "accessors":[{"bufferView":0,"count":3,"type":"VEC3"},{"bufferView":1,"componentType":5123,"count":3}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}]}"#;
        let g = load(&glb(json, &bin), "x.glb", &mut NoExternal).unwrap();
        assert!(g.meshes[0].primitives.is_empty());
        // A count past the view is cut to what fits.
        let json = r#"{"buffers":[{"byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"count":1000,"type":"VEC3"}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]}"#;
        let g = load(&glb(json, &f32s(&[0.0; 9])), "x.glb", &mut NoExternal).unwrap();
        assert_eq!(g.meshes[0].primitives[0].positions.len(), 3);
    }

    #[test]
    fn a_model_that_names_much_very_often_is_refused() {
        struct Big;
        impl External for Big {
            fn resolve(&mut self, uri: &str) -> Option<String> {
                Some(uri.into())
            }
            fn read(&mut self, _: &str) -> Option<Vec<u8>> {
                Some(vec![0; 8 << 20])
            }
        }
        let doc = |key: &str, each: &str, n: usize| {
            format!("{{\"{key}\":[{}]}}", vec![each; n].join(","))
        };
        let open = |t: String| load(t.as_bytes(), "assets/models/t.gltf", &mut Big);
        assert!(open(doc("buffers", r#"{"uri":"b.bin"}"#, 30)).is_ok());
        assert!(open(doc("buffers", r#"{"uri":"b.bin"}"#, 300)).is_err());
        assert!(open(doc("materials", "{}", 200_000)).is_err());
        let prims = vec!["{}"; 200_000].join(",");
        assert!(open(format!(r#"{{"meshes":[{{"primitives":[{prims}]}}]}}"#)).is_err());
    }

    /// Damaged at random, with a fixed seed: no panic, no vast memory.
    #[test]
    fn damaged_models_do_no_harm() {
        let whole = triangle();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut any = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        for _ in 0..60_000 {
            let mut b = whole.clone();
            for _ in 0..1 + any(4) {
                let at = any(b.len());
                b[at] = [b'0', b'9', b'-', b'e', 0, 0xFF, b'8', any(256) as u8][any(8)];
            }
            if any(5) == 0 {
                b.truncate(any(b.len()));
            }
            if let Ok(g) = load(&b, "t.glb", &mut NoExternal) {
                let _ = (g.vertex_array().len(), g.triangle_array().len());
            }
        }
    }

    #[test]
    fn gltf_buffers_from_data_uris_and_external_files() {
        struct Files;
        impl External for Files {
            fn resolve(&mut self, uri: &str) -> Option<String> {
                Some(format!("assets/models/{uri}"))
            }
            fn read(&mut self, path: &str) -> Option<Vec<u8>> {
                (path == "assets/models/t.bin")
                    .then(|| f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]))
            }
        }
        // "AAAAAAAAAAAAAAAA..." is zeros; one buffer external, one inline.
        let json = r#"{"buffers":[{"uri":"t.bin","byteLength":36},
                {"uri":"data:application/octet-stream;base64,AACAPwAAAAAAAAAA","byteLength":12},
                {"uri":"/etc/passwd","byteLength":12}],
            "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":1,"byteLength":12}],
            "accessors":[{"bufferView":0,"count":3,"type":"VEC3"},{"bufferView":1,"count":1,"type":"VEC3"}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}]}"#;
        let g = load(json.as_bytes(), "assets/models/t.gltf", &mut Files).unwrap();
        let p = &g.meshes[0].primitives[0];
        assert_eq!(p.positions[2], [0.0, 1.0, 0.0]);
        let n = p.normals.as_ref().unwrap();
        assert_eq!((n.rows(), n.f32_at(0, 0)), (1, 1.0));
        assert!(base64_decode("QQ").is_err());
        assert_eq!(base64_decode("QQ==").unwrap(), b"A");
        assert_eq!(base64_decode("QUJD").unwrap(), b"ABC");
    }

    #[test]
    fn an_embedded_image_is_found_by_its_view() {
        let bin = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let json = r#"{"buffers":[{"byteLength":8}],"bufferViews":[{"buffer":0,"byteOffset":2,"byteLength":4}],
            "images":[{"bufferView":0,"mimeType":"image/jpeg"}],"textures":[{"source":0}],
            "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}]}"#;
        let g = load(&glb(json, &bin), "x.glb", &mut NoExternal).unwrap();
        let m = g.material("material_0").unwrap();
        assert_eq!(
            m.texture,
            Some(TextureRef::Embedded {
                view: 0,
                mime: "image/jpeg".into()
            })
        );
        assert_eq!(g.view_bytes(0), Some(&[3u8, 4, 5, 6][..]));
    }

    #[test]
    fn flat_normals_face_each_triangle() {
        let n = flat_normals(&[
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [5.0, 5.0, 5.0],
        ]);
        assert_eq!(
            n,
            [
                [0.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 1.0, 0.0]
            ]
        );
        let n = flat_normals(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!(n[0], [0.0, -1.0, 0.0]);
    }
}
