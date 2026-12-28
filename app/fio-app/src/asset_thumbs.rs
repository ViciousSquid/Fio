//! The Asset Browser's pictures, made off the UI thread: image thumbnails
//! decoded at no more than 90 pixels a slot, image sizes from headers,
//! animated GIF frames, models drawn shaded (or as wireframes), and the
//! disk cache of the shaded ones.
//!
//! Python reference: `editor/asset_thumbnails.py` (`decode_image`,
//! `read_size`, `shrink`), `editor/model_thumbnails.py` (`load_obj`,
//! `rasterize`, `shade`, `render`, `thumbnail`, `cache_path`),
//! `editor/asset_browser.py` (`render_obj_thumbnail`, the wireframe),
//! `engine/animated_texture.py` (`is_animated_gif`, `decode_gif_frames`).
//!
//! Deviations: images are scaled with Pillow's bicubic (`pil_resize`)
//! where Qt's reader scales with its own smooth filter, so a thumbnail's
//! pixels differ slightly (its size does not). The model rasteriser is
//! Python's, in Rust, per triangle (no NumPy chunks): its picture matches
//! Python's to rounding. GLB models are
//! read by `model_glb` (`model_thumbnails.load_glb`, `render_glb_thumbnail`).

use crate::asset_browser::{fit_box, scaled_keep_aspect, THUMBNAIL_EDGE};
use crate::asset_index::{AssetIndex, Stamp};
use std::path::{Path, PathBuf};

/// An RGBA8 picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }
}

/// Decode an image file's bytes as RGBA8.
pub fn decode_rgba(bytes: &[u8]) -> Option<Picture> {
    let img = fio_sim::pictures::load(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(Picture {
        w,
        h,
        rgba: img.into_raw(),
    })
}

/// `shrink(image, edge)`: fitted inside its `fit_box` (aspect kept), as it
/// is when it already fits.
pub fn shrink(p: Picture, edge: u32) -> Picture {
    let (bw, bh) = fit_box(p.w as i64, p.h as i64, edge);
    if p.w <= bw && p.h <= bh {
        return p;
    }
    let (w, h) = scaled_keep_aspect(p.w, p.h, bw, bh);
    let (w, h) = (w.max(1), h.max(1));
    Picture {
        w,
        h,
        rgba: crate::pil_resize::bicubic_rgba(&p.rgba, p.w, p.h, w, h),
    }
}

/// `decode_image(path)`: the image asset at no more than `edge` a slot;
/// None when it cannot be read.
pub fn decode_image(index: &AssetIndex, rel: &str, edge: u32) -> Option<Picture> {
    let bytes = index.bytes(rel)?;
    decode_rgba(&bytes).map(|p| shrink(p, edge))
}

/// `read_size(path)`: the image's `(width, height)` from its header,
/// `(0, 0)` when unreadable.
pub fn read_size(index: &AssetIndex, rel: &str) -> (u32, u32) {
    let size = |bytes: &[u8]| {
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()
    };
    if index.is_loose_file(rel) {
        // A header's worth is enough for every format the browser lists.
        use std::io::Read;
        if let Ok(f) = std::fs::File::open(fio_format::user_files::find(index.root(), rel)) {
            let mut head = Vec::with_capacity(64 * 1024);
            if f.take(64 * 1024).read_to_end(&mut head).is_ok() {
                if let Some(s) = size(&head) {
                    return s;
                }
            }
        }
    }
    index.bytes(rel).and_then(|b| size(&b)).unwrap_or((0, 0))
}

/// `MIN_FRAME_SECONDS`, `DEFAULT_FRAME_SECONDS`.
pub const MIN_FRAME_SECONDS: f64 = 0.02;
pub const DEFAULT_FRAME_SECONDS: f64 = 0.1;

/// `_frame_seconds`: a frame's delay; under 11 ms means the default.
pub fn frame_seconds(ms: f64) -> f64 {
    let s = ms / 1000.0;
    if s < 0.011 {
        DEFAULT_FRAME_SECONDS
    } else {
        s.max(MIN_FRAME_SECONDS)
    }
}

/// `is_animated_gif`: a GIF with more than one frame.
pub fn is_animated_gif(bytes: &[u8]) -> bool {
    let Some(frames) = fio_sim::pictures::gif_frames(bytes) else {
        return false;
    };
    frames.take(2).filter(Result::is_ok).count() > 1
}

/// `decode_gif_frames` scaled to fit `box_` (the tile's preview frames):
/// each frame and its seconds.
pub fn gif_frames(bytes: &[u8], box_: (u32, u32)) -> Vec<(Picture, f64)> {
    let Some(frames) = fio_sim::pictures::gif_frames(bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for frame in frames {
        let Ok(frame) = frame else { break };
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = if den == 0 {
            DEFAULT_FRAME_SECONDS * 1000.0
        } else {
            num as f64 / den as f64
        };
        let buf = frame.into_buffer();
        let (w, h) = buf.dimensions();
        let (tw, th) = scaled_keep_aspect(w, h, box_.0, box_.1);
        let p = Picture {
            w,
            h,
            rgba: buf.into_raw(),
        };
        let p = if (tw, th) == (w, h) || tw == 0 || th == 0 {
            p
        } else {
            Picture {
                w: tw,
                h: th,
                rgba: crate::pil_resize::bicubic_rgba(&p.rgba, w, h, tw, th),
            }
        };
        out.push((p, frame_seconds(ms)));
        // (All of them are held: one that is too long ends sooner.)
        if out.len() * out[0].0.rgba.len() > 128 << 20 {
            break;
        }
    }
    out
}

// -- models: the shaded picture -------------------------------------------------

/// `RENDER_VERSION` (bump when the picture changes).
pub const RENDER_VERSION: u32 = 1;
pub const SUPERSAMPLE: u32 = 2;
pub const MARGIN: f64 = 0.06;
pub const TEXTURE_EDGE: u32 = 256;
const KEY_LIGHT: [f64; 3] = [-0.45, 0.65, 0.62];
const FILL_LIGHT: [f64; 3] = [0.7, -0.1, 0.7];
const AMBIENT: f64 = 0.32;

/// A material: colour, texture (RGB8, w, h) and whether V counts up from
/// the image's foot (OBJ).
pub struct ThumbMaterial {
    pub rgb: [f64; 3],
    pub texture: Option<(Vec<u8>, u32, u32)>,
    pub flip_v: bool,
}

/// A model as the rasteriser reads it, per triangle corner
/// (`model_thumbnails.Mesh`).
pub struct ThumbMesh {
    pub positions: Vec<[[f64; 3]; 3]>,
    pub normals: Vec<[[f64; 3]; 3]>,
    /// NaN where missing.
    pub uvs: Vec<[[f64; 2]; 3]>,
    pub material: Vec<usize>,
    pub materials: Vec<ThumbMaterial>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// `_face_normals`.
fn face_normal(p: &[[f64; 3]; 3]) -> [f64; 3] {
    let f = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let l = norm(f);
    if l > 1e-20 {
        let d = l.max(1e-30);
        [f[0] / d, f[1] / d, f[2] / d]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// PIL's `Image.thumbnail` size for `(w, h)` into `(x, y)` (aspect kept,
/// rounded towards the closer aspect), None when it already fits.
pub fn pil_thumbnail_size(w: u32, h: u32, x: u32, y: u32) -> Option<(u32, u32)> {
    let (mut x, mut y) = (x as f64, y as f64);
    let aspect = w as f64 / h as f64;
    let round_aspect = |number: f64, key: &dyn Fn(f64) -> f64| -> f64 {
        let (lo, hi) = (number.floor(), number.ceil());
        let pick = if key(hi) < key(lo) { hi } else { lo };
        pick.max(1.0)
    };
    if x / y >= aspect {
        let yy = y;
        x = round_aspect(y * aspect, &|n| (aspect - n / yy).abs());
    } else {
        let xx = x;
        y = round_aspect(x / aspect, &|n| {
            if n == 0.0 {
                0.0
            } else {
                (aspect - xx / n).abs()
            }
        });
    }
    if x >= w as f64 && y >= h as f64 {
        return None;
    }
    Some((x as u32, y as u32))
}

/// `_texture_array`: an image's bytes as RGB8 no bigger than 256 a side.
fn texture_array(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let p = decode_rgba(bytes)?;
    match pil_thumbnail_size(p.w, p.h, TEXTURE_EDGE, TEXTURE_EDGE) {
        Some((w, h)) => {
            // `thumbnail`'s reducing_gap 2: a box reduce first, by the
            // whole factor that leaves twice the size, then bicubic.
            let fx = ((p.w as f64 / w as f64 / 2.0) as u32).max(1);
            let fy = ((p.h as f64 / h as f64 / 2.0) as u32).max(1);
            let (rgba, sw, sh) = if fx > 1 || fy > 1 {
                crate::pil_resize::reduce_rgba(&p.rgba, p.w, p.h, fx, fy)
            } else {
                (p.rgba, p.w, p.h)
            };
            Some((crate::pil_resize::bicubic_rgb(&rgba, sw, sh, w, h), w, h))
        }
        None => {
            let rgb: Vec<u8> = p
                .rgba
                .chunks_exact(4)
                .flat_map(|c| [c[0], c[1], c[2]])
                .collect();
            Some((rgb, p.w, p.h))
        }
    }
}

/// `load_obj(path)` (`model_thumbnails`): the triangles in file order,
/// face normals unless the file gives all three, the materials' colours
/// and textures.
pub fn load_obj_mesh(index: &AssetIndex, rel: &str) -> Option<ThumbMesh> {
    use crate::model_obj;
    let bytes = index.bytes(rel)?;
    if bytes.len() > model_obj::MAX_OBJ_FILE_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let d = model_obj::parse_obj(&text)?;
    if d.vertices.is_empty() {
        return None;
    }
    let tris = model_obj::triangles(&d);
    let mut src = index;
    let mut materials_mtl: Vec<(String, model_obj::MtlMaterial)> = Vec::new();
    if let Some(lib) = &d.mtllib {
        if let Some(mtl_path) = model_obj::join_confined(&[crate::asset_browser::dirname(rel), lib])
        {
            if let Some(t) = src.bytes(&mtl_path).and_then(|b| String::from_utf8(b).ok()) {
                model_obj::parse_mtl(
                    &t,
                    crate::asset_browser::dirname(&mtl_path),
                    &mut materials_mtl,
                );
            }
        }
    }
    let nv = d.vertices.len() as i64;
    let (mut positions, mut normals, mut uvs, mut material) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (corners, m) in tris {
        if !corners.iter().all(|c| c[0] >= 0 && c[0] < nv) {
            continue;
        }
        let p = corners.map(|c| d.vertices[c[0] as usize]);
        let mut n = [face_normal(&p); 3];
        if !d.normals.is_empty()
            && corners
                .iter()
                .all(|c| c[2] >= 0 && (c[2] as usize) < d.normals.len())
        {
            n = corners.map(|c| d.normals[c[2] as usize]);
        }
        let mut uv = [[f64::NAN; 2]; 3];
        if !d.texcoords.is_empty()
            && corners
                .iter()
                .all(|c| c[1] >= 0 && (c[1] as usize) < d.texcoords.len())
        {
            uv = corners.map(|c| d.texcoords[c[1] as usize]);
        }
        positions.push(p);
        normals.push(n);
        uvs.push(uv);
        material.push(m as usize);
    }
    if positions.is_empty() {
        return None;
    }
    let mut materials = Vec::new();
    for name in &d.material_names {
        let name = name.as_deref();
        let find = |n: &str| materials_mtl.iter().find(|(k, _)| k == n).map(|(_, m)| m);
        let m = name.and_then(find).or_else(|| find("default"));
        let rgb = m.map_or([0.8; 3], |m| m.colour);
        let texture = m
            .and_then(|m| m.texture.as_ref().map(|t| (m.mtl_dir.clone(), t.clone())))
            .and_then(|(dir, t)| {
                let r = model_obj::resolve_texture(&mut src, &dir, &t);
                let path = r.direct?;
                texture_array(&index.bytes(&path)?)
            });
        materials.push(ThumbMaterial {
            rgb,
            texture,
            flip_v: true,
        });
    }
    Some(ThumbMesh {
        positions,
        normals,
        uvs,
        material,
        materials,
    })
}

/// `load_glb(path)` (`model_thumbnails`): every triangle-list primitive's
/// triangles in order, its own normals when it has one per vertex (else
/// face normals), the materials' colours and textures (V down the image,
/// as glTF's runs); a primitive with no material draws grey.
pub fn load_glb_mesh(index: &AssetIndex, rel: &str) -> Option<ThumbMesh> {
    use crate::model_glb;
    use fio_format::gltf::{TextureRef, MODE_TRIANGLES};
    let bytes = index.bytes(rel)?;
    let mut src = index;
    let g = model_glb::parse(&mut src, rel, &bytes)?;
    // `list(loader.materials)`: each name once, where it was first given.
    let mut names: Vec<&str> = Vec::new();
    for m in &g.materials {
        if !names.contains(&m.name.as_str()) {
            names.push(&m.name);
        }
    }
    let (mut positions, mut normals, mut uvs, mut material) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for prim in g.primitives() {
        if prim.mode != MODE_TRIANGLES {
            continue;
        }
        let n = prim.positions.len();
        let tri: Vec<i64> = prim
            .indices
            .clone()
            .unwrap_or_else(|| (0..n as i64).collect());
        let mat = prim
            .material
            .as_deref()
            .and_then(|m| names.iter().position(|k| *k == m))
            .unwrap_or(names.len());
        let own_normals = prim
            .normals
            .as_ref()
            .filter(|a| a.comps >= 3 && a.rows() >= n);
        let own_uvs = prim.uvs.as_ref().filter(|a| a.comps >= 2 && a.rows() >= n);
        for t in tri.chunks_exact(3) {
            let p = [0, 1, 2].map(|k| prim.positions[t[k] as usize].map(|c| c as f64));
            let nr = match own_normals {
                Some(a) => [0, 1, 2].map(|k| [0, 1, 2].map(|c| a.f32_at(t[k] as usize, c) as f64)),
                None => [face_normal(&p); 3],
            };
            let uv = match own_uvs {
                Some(a) => [0, 1, 2].map(|k| [0, 1].map(|c| a.f32_at(t[k] as usize, c) as f64)),
                None => [[f64::NAN; 2]; 3],
            };
            positions.push(p);
            normals.push(nr);
            uvs.push(uv);
            material.push(mat);
        }
    }
    if positions.is_empty() {
        return None;
    }
    let mut materials: Vec<ThumbMaterial> = names
        .iter()
        .map(|name| {
            let m = g.material(name).expect("a named material");
            // `_glb_texture`: inside the file, a data URI, or a file beside it.
            let texture = m.texture.as_ref().and_then(|t| {
                let bytes = match t {
                    TextureRef::Embedded { view, .. } => g.view_bytes(*view)?.to_vec(),
                    TextureRef::Uri(uri) if uri.starts_with("data:") => {
                        model_glb::data_uri_bytes(uri)?
                    }
                    TextureRef::Uri(uri) => index.bytes(&model_glb::companion(
                        rel,
                        &fio_format::gltf::percent_decode(uri),
                    )?)?,
                };
                texture_array(&bytes)
            });
            ThumbMaterial {
                rgb: m.color,
                texture,
                flip_v: false,
            }
        })
        .collect();
    materials.push(ThumbMaterial {
        rgb: [0.8; 3],
        texture: None,
        flip_v: false,
    });
    Some(ThumbMesh {
        positions,
        normals,
        uvs,
        material,
        materials,
    })
}

/// `_view_matrix`: turned 45 degrees about Y, tipped 30 down.
fn view_matrix() -> [[f64; 3]; 3] {
    let (yaw, pitch) = (45f64.to_radians(), 30f64.to_radians());
    let (cy, sy, cx, sx) = (yaw.cos(), yaw.sin(), pitch.cos(), pitch.sin());
    let y = [[cy, 0.0, -sy], [0.0, 1.0, 0.0], [sy, 0.0, cy]];
    let p = [[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]];
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = p[i][0] * y[0][j] + p[i][1] * y[1][j] + p[i][2] * y[2][j];
        }
    }
    out
}

fn apply(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        v[0] * m[0][0] + v[1] * m[0][1] + v[2] * m[0][2],
        v[0] * m[1][0] + v[1] * m[1][1] + v[2] * m[1][2],
        v[0] * m[2][0] + v[1] * m[2][1] + v[2] * m[2][2],
    ]
}

/// `rasterize(mesh, size)`: per pixel the nearest triangle and its
/// barycentrics (-1 where empty). A pixel goes to the last triangle, in
/// file order, at the greatest depth -- NumPy's `maximum.at` then `>=`.
pub fn rasterize(mesh: &ThumbMesh, size: usize) -> Option<(Vec<i64>, Vec<[f64; 3]>)> {
    let view = view_matrix();
    let corners: Vec<[[f64; 3]; 3]> = mesh
        .positions
        .iter()
        .map(|t| t.map(|p| apply(&view, p)))
        .collect();
    let finite: Vec<bool> = corners
        .iter()
        .map(|t| t.iter().all(|p| p.iter().all(|c| c.is_finite())))
        .collect();
    if !finite.iter().any(|&f| f) {
        return None;
    }
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for (t, _) in corners.iter().zip(&finite).filter(|(_, f)| **f) {
        for p in t {
            for a in 0..3 {
                low[a] = low[a].min(p[a]);
                high[a] = high[a].max(p[a]);
            }
        }
    }
    let extent = (high[0] - low[0]).max(high[1] - low[1]);
    let sizef = size as f64;
    let scale = if extent > 0.0 {
        sizef * (1.0 - 2.0 * MARGIN) / extent
    } else {
        1.0
    };
    let centre = [(low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5];
    let mut zbuf = vec![f64::NEG_INFINITY; size * size];
    let mut owner = vec![-1i64; size * size];
    let mut bary = vec![[0.0f64; 3]; size * size];
    for (t, tri) in corners.iter().enumerate() {
        if !finite[t] {
            continue;
        }
        let sx = tri.map(|p| sizef * 0.5 + (p[0] - centre[0]) * scale);
        let sy = tri.map(|p| sizef * 0.5 - (p[1] - centre[1]) * scale);
        let depth = tri.map(|p| p[2]);
        let (x0, y0, x1, y1, x2, y2) = (sx[0], sy[0], sx[1], sy[1], sx[2], sy[2]);
        let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
        let lo_x = (x0.min(x1).min(x2) - 0.5).ceil().clamp(0.0, sizef);
        let hi_x = (x0.max(x1).max(x2) - 0.5).floor().clamp(-1.0, sizef - 1.0);
        let lo_y = (y0.min(y1).min(y2) - 0.5).ceil().clamp(0.0, sizef);
        let hi_y = (y0.max(y1).max(y2) - 0.5).floor().clamp(-1.0, sizef - 1.0);
        if area.abs() <= 1e-9 || hi_x - lo_x + 1.0 <= 0.0 || hi_y - lo_y + 1.0 <= 0.0 {
            continue;
        }
        let inv = 1.0 / area;
        for py in lo_y as i64..=hi_y as i64 {
            let cy = py as f64 + 0.5;
            for px in lo_x as i64..=hi_x as i64 {
                let cx = px as f64 + 0.5;
                let b0 = ((x1 - cx) * (y2 - cy) - (x2 - cx) * (y1 - cy)) * inv;
                let b1 = ((x2 - cx) * (y0 - cy) - (x0 - cx) * (y2 - cy)) * inv;
                let b2 = 1.0 - b0 - b1;
                if b0 < -1e-6 || b1 < -1e-6 || b2 < -1e-6 {
                    continue;
                }
                let z = b0 * depth[0] + b1 * depth[1] + b2 * depth[2];
                let pixel = py as usize * size + px as usize;
                if z >= zbuf[pixel] {
                    zbuf[pixel] = z;
                    owner[pixel] = t as i64;
                    bary[pixel] = [b0, b1, b2];
                }
            }
        }
    }
    Some((owner, bary))
}

/// `shade(mesh, owner, bary)`: RGBA floats 0..1.
pub fn shade(mesh: &ThumbMesh, owner: &[i64], bary: &[[f64; 3]]) -> Vec<[f64; 4]> {
    let view = view_matrix();
    let unit = |v: [f64; 3]| {
        let l = norm(v);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let (key, fill) = (unit(KEY_LIGHT), unit(FILL_LIGHT));
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    owner
        .iter()
        .zip(bary)
        .map(|(&t, b)| {
            if t < 0 {
                return [0.0; 4];
            }
            let t = t as usize;
            let ns = &mesh.normals[t];
            let mut n = [0.0; 3];
            for (d, nd) in n.iter_mut().enumerate() {
                *nd = b[0] * ns[0][d] + b[1] * ns[1][d] + b[2] * ns[2][d];
            }
            let mut n = apply(&view, n);
            let l = norm(n).max(1e-12);
            n = [n[0] / l, n[1] / l, n[2] / l];
            if n[2] < 0.0 {
                n = [-n[0], -n[1], -n[2]];
            }
            let light = AMBIENT + 0.78 * dot(n, key).max(0.0) + 0.22 * dot(n, fill).max(0.0);
            let m = &mesh.materials[mesh.material[t]];
            let mut colour = m.rgb;
            if let Some((tex, w, h)) = &m.texture {
                let uv = &mesh.uvs[t];
                let u = b[0] * uv[0][0] + b[1] * uv[1][0] + b[2] * uv[2][0];
                let v = b[0] * uv[0][1] + b[1] * uv[1][1] + b[2] * uv[2][1];
                if u.is_finite() && v.is_finite() {
                    let (u, v) = (u.rem_euclid(1.0), v.rem_euclid(1.0));
                    let col = ((u * *w as f64) as i64).min(*w as i64 - 1) as usize;
                    let vv = if m.flip_v { 1.0 - v } else { v };
                    let row = ((vv * *h as f64) as i64).min(*h as i64 - 1) as usize;
                    let px = &tex[(row * *w as usize + col) * 3..];
                    colour = [0, 1, 2].map(|c| px[c] as f64 / 255.0 * m.rgb[c]);
                }
            }
            [
                (colour[0] * light).clamp(0.0, 1.0),
                (colour[1] * light).clamp(0.0, 1.0),
                (colour[2] * light).clamp(0.0, 1.0),
                1.0,
            ]
        })
        .collect()
}

/// `render(path, edge)`: the mesh drawn at twice the edge and averaged
/// down (premultiplied), as RGBA8; None when there is nothing to draw.
pub fn render_mesh(mesh: &ThumbMesh, edge: u32) -> Option<Picture> {
    let s = SUPERSAMPLE as usize;
    let edge = edge as usize;
    let size = edge * s;
    let (owner, bary) = rasterize(mesh, size)?;
    let pic = shade(mesh, &owner, &bary);
    let mut out = vec![0u8; edge * edge * 4];
    let mut any = false;
    for y in 0..edge {
        for x in 0..edge {
            let mut acc = [0.0f64; 4];
            for dy in 0..s {
                for dx in 0..s {
                    let p = pic[(y * s + dy) * size + x * s + dx];
                    acc[0] += p[0] * p[3];
                    acc[1] += p[1] * p[3];
                    acc[2] += p[2] * p[3];
                    acc[3] += p[3];
                }
            }
            let n = (s * s) as f64;
            let a = acc[3] / n;
            let rgb = [0, 1, 2].map(|c| {
                if a > 0.0 {
                    (acc[c] / n) / a.max(1e-12)
                } else {
                    0.0
                }
            });
            any |= a > 0.0;
            let o = &mut out[(y * edge + x) * 4..];
            for c in 0..3 {
                o[c] = (rgb[c].clamp(0.0, 1.0) * 255.0).round_ties_even() as u8;
            }
            o[3] = (a.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8;
        }
    }
    any.then_some(Picture {
        w: edge as u32,
        h: edge as u32,
        rgba: out,
    })
}

/// Something as long and thin as a hoist's chain would be a hair: of what is
/// more than this many times as long as it is wide, a piece is drawn.
const SLENDER: f64 = 16.0;

/// The piece from the middle of a slender mesh; any other as it is.
fn piece(mut mesh: ThumbMesh) -> ThumbMesh {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in mesh.positions.iter().flatten() {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let size = [0, 1, 2].map(|k| hi[k] - lo[k]);
    let long = (0..3).fold(0, |a, k| if size[k] > size[a] { k } else { a });
    let wide = (0..3)
        .filter(|&k| k != long)
        .map(|k| size[k])
        .fold(0.0, f64::max);
    if !(wide > 0.0 && size[long] > SLENDER * wide) {
        return mesh;
    }
    let middle = (lo[long] + hi[long]) / 2.0;
    let near = |t: &[[f64; 3]; 3]| t.iter().all(|p| (p[long] - middle).abs() < wide * 2.0);
    let keep: Vec<bool> = mesh.positions.iter().map(near).collect();
    if !keep.contains(&true) {
        return mesh;
    }
    fn only<T>(v: &mut Vec<T>, keep: &[bool]) {
        let mut k = keep.iter();
        v.retain(|_| *k.next().unwrap_or(&true));
    }
    only(&mut mesh.positions, &keep);
    only(&mut mesh.normals, &keep);
    only(&mut mesh.uvs, &keep);
    only(&mut mesh.material, &keep);
    mesh
}

/// The model at `rel` drawn shaded, or None (unreadable, or nothing to
/// draw).
pub fn render_model(index: &AssetIndex, rel: &str, edge: u32) -> Option<Picture> {
    let mesh = match crate::asset_browser::ext_of(rel).as_str() {
        ".obj" => load_obj_mesh(index, rel)?,
        ".glb" | ".gltf" => load_glb_mesh(index, rel)?,
        _ => return None,
    };
    render_mesh(&piece(mesh), edge)
}

// -- models: the wireframe (`render_obj_thumbnail`) ------------------------------

fn blend(img: &mut [u8], w: usize, h: usize, x: i64, y: i64, a: f64, c: [u8; 3]) {
    if x < 0 || y < 0 || x as usize >= w || y as usize >= h || a <= 0.0 {
        return;
    }
    let p = &mut img[(y as usize * w + x as usize) * 4..];
    let a = a.min(1.0);
    for k in 0..3 {
        p[k] = (p[k] as f64 * (1.0 - a) + c[k] as f64 * a).round() as u8;
    }
}

/// An antialiased line (Xiaolin Wu), as QPainter's antialiased 1 px pen.
fn line(
    img: &mut [u8],
    w: usize,
    h: usize,
    (mut x0, mut y0): (f64, f64),
    (mut x1, mut y1): (f64, f64),
    c: [u8; 3],
) {
    let steep = (y1 - y0).abs() > (x1 - x0).abs();
    if steep {
        std::mem::swap(&mut x0, &mut y0);
        std::mem::swap(&mut x1, &mut y1);
    }
    if x0 > x1 {
        std::mem::swap(&mut x0, &mut x1);
        std::mem::swap(&mut y0, &mut y1);
    }
    let dx = x1 - x0;
    let grad = if dx.abs() < 1e-12 {
        1.0
    } else {
        (y1 - y0) / dx
    };
    let mut plot = |x: i64, y: i64, a: f64| {
        if steep {
            blend(img, w, h, y, x, a, c)
        } else {
            blend(img, w, h, x, y, a, c)
        }
    };
    let (xs, xe) = (x0.round() as i64, x1.round() as i64);
    for x in xs..=xe {
        let y = y0 + grad * (x as f64 - x0) - 0.5;
        let fy = y.floor();
        let f = y - fy;
        plot(x, fy as i64, 1.0 - f);
        plot(x, fy as i64 + 1, f);
    }
}

/// `render_obj_thumbnail`: the OBJ's faces as cyan lines from the
/// thumbnail's view (its first 10,000 lines), on the dark slate.
pub fn wireframe(index: &AssetIndex, rel: &str, edge: u32) -> Option<Picture> {
    if crate::model_glb::is_gltf(rel) {
        return glb_wireframe(index, rel, edge);
    }
    let bytes = index.bytes(rel)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut faces: Vec<Vec<i64>> = Vec::new();
    let mut up_tag = None;
    for line in text.split_inclusive('\n').take(10000) {
        if line.starts_with('#') {
            up_tag = crate::model_obj::up_axis_tag(line.trim_end()).or(up_tag);
        } else if let Some(rest) = line.strip_prefix("v ") {
            let p: Vec<&str> = rest.split_whitespace().collect();
            let v = (|| {
                Some([
                    p.first()?.parse().ok()?,
                    p.get(1)?.parse().ok()?,
                    p.get(2)?.parse().ok()?,
                ])
            })()?;
            vertices.push(v);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let mut f = Vec::new();
            for part in rest.split_whitespace() {
                f.push(part.split('/').next()?.parse::<i64>().ok()? - 1);
            }
            faces.push(f);
        }
    }
    if vertices.is_empty() {
        return None;
    }
    let mut span = fio_physics::obj::NOTHING;
    for v in &vertices {
        fio_physics::obj::widen(&mut span, v);
    }
    if fio_physics::obj::is_z_up(&span, up_tag) {
        for v in &mut vertices {
            *v = [v[0], v[2], -v[1]];
        }
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &vertices {
        for i in 0..3 {
            lo[i] = lo[i].min(v[i]);
            hi[i] = hi[i].max(v[i]);
        }
    }
    let centre = [0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0);
    let mut scale = (0..3).map(|i| (hi[i] - lo[i]) / 2.0).fold(0.0, f64::max);
    if scale == 0.0 {
        scale = 1.0;
    }
    let (cy, sy) = (45f64.to_radians().cos(), 45f64.to_radians().sin());
    let (cx, sx) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
    let (wf, hf) = (edge as f64, edge as f64);
    let pts: Vec<(f64, f64)> = vertices
        .iter()
        .map(|v| {
            let (x, y, z) = (
                (v[0] - centre[0]) / scale,
                (v[1] - centre[1]) / scale,
                (v[2] - centre[2]) / scale,
            );
            let rx = x * cy - z * sy;
            let rz = x * sy + z * cy;
            let ry = y * cx - rz * sx;
            (wf / 2.0 + rx * (wf * 0.4), hf / 2.0 - ry * (hf * 0.4))
        })
        .collect();
    let (w, h) = (edge as usize, edge as usize);
    let mut img: Vec<u8> = [50u8, 50, 60, 255].repeat(w * h);
    for f in &faces {
        if f.len() < 2 || f.iter().any(|&i| i < 0 || i as usize >= pts.len()) {
            continue;
        }
        for k in 0..f.len() {
            let a = pts[f[k] as usize];
            let b = pts[f[(k + 1) % f.len()] as usize];
            line(&mut img, w, h, a, b, [0, 200, 255]);
        }
    }
    Some(Picture {
        w: edge,
        h: edge,
        rgba: img,
    })
}

/// `MAX_THUMBNAIL_TRIANGLES`: a bigger model draws an evenly spaced sample.
pub const MAX_THUMBNAIL_TRIANGLES: usize = 20_000;

/// `render_glb_thumbnail` (`_thumbnail_lines`): every triangle's three
/// edges, in order, as cyan lines from the thumbnail's view on the dark
/// slate; edges at a vertex out of range or not finite are left out.
pub fn glb_wireframe(index: &AssetIndex, rel: &str, edge: u32) -> Option<Picture> {
    let bytes = index.bytes(rel)?;
    let mut src = index;
    let g = crate::model_glb::parse(&mut src, rel, &bytes)?;
    let vertices: Vec<[f64; 3]> = g
        .vertex_array()
        .into_iter()
        .map(|v| v.map(|c| c as f64))
        .collect();
    if vertices.is_empty() {
        return None;
    }
    let (w, h) = (edge as usize, edge as usize);
    let mut img: Vec<u8> = [50u8, 50, 60, 255].repeat(w * h);
    let finite = |v: &[f64; 3]| v.iter().all(|c| c.is_finite());
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in vertices.iter().filter(|v| finite(v)) {
        for i in 0..3 {
            lo[i] = lo[i].min(v[i]);
            hi[i] = hi[i].max(v[i]);
        }
    }
    let mut triangles = g.triangle_array();
    if lo[0].is_finite() && !triangles.is_empty() {
        let centre = [0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0);
        let mut scale = (0..3).map(|i| (hi[i] - lo[i]) / 2.0).fold(0.0, f64::max);
        if scale == 0.0 {
            scale = 1.0;
        }
        let (cy, sy) = (45f64.to_radians().cos(), 45f64.to_radians().sin());
        let (cx, sx) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        let (wf, hf) = (edge as f64, edge as f64);
        let pts: Vec<(f64, f64)> = vertices
            .iter()
            .map(|v| {
                let (x, y, z) = (
                    (v[0] - centre[0]) / scale,
                    (v[1] - centre[1]) / scale,
                    (v[2] - centre[2]) / scale,
                );
                let rx = x * cy - z * sy;
                let rz = x * sy + z * cy;
                let ry = y * cx - rz * sx;
                (wf / 2.0 + rx * (wf * 0.4), hf / 2.0 - ry * (hf * 0.4))
            })
            .collect();
        if triangles.len() > MAX_THUMBNAIL_TRIANGLES {
            let step = triangles.len().div_ceil(MAX_THUMBNAIL_TRIANGLES);
            triangles = triangles.into_iter().step_by(step).collect();
        }
        let usable = |i: i64| {
            i >= 0
                && (i as usize) < pts.len()
                && pts[i as usize].0.is_finite()
                && pts[i as usize].1.is_finite()
        };
        for t in &triangles {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if usable(a) && usable(b) {
                    line(
                        &mut img,
                        w,
                        h,
                        pts[a as usize],
                        pts[b as usize],
                        [0, 200, 255],
                    );
                }
            }
        }
    }
    Some(Picture {
        w: edge,
        h: edge,
        rgba: img,
    })
}

// -- the disk cache -------------------------------------------------------------

/// Where rendered thumbnails are kept (`model_thumbnails.cache_dir`).
pub fn cache_dir() -> PathBuf {
    crate::settings::cache_folders()
        .into_iter()
        .next()
        .unwrap_or_else(|| crate::settings::user_data_dir().join("cache/thumbnails"))
}

fn fnv(seed: u64, bytes: &[u8]) -> u64 {
    let mut h = seed;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// The disk-cache file of a model's thumbnail at `stamp` (`cache_path`;
/// the native editor's own names, beside Python's).
pub fn cache_path(dir: &Path, root: &Path, rel: &str, stamp: &Stamp, edge: u32) -> PathBuf {
    let key = format!(
        "fio-rs\0{}\0{}\0{}\0{}\0{}",
        root.display(),
        rel,
        stamp.key(),
        edge,
        RENDER_VERSION
    );
    let a = fnv(0xcbf29ce484222325, key.as_bytes());
    let b = fnv(0x84222325cbf29ce4, key.as_bytes());
    dir.join(format!("rs-{a:016x}{b:016x}.png"))
}

/// Read a cached thumbnail: `Some(Some(picture))`, `Some(None)` for the
/// "could not be drawn" marker (1x1), None when absent or unreadable.
pub fn read_cached(path: &Path, edge: u32) -> Option<Option<Picture>> {
    let bytes = std::fs::read(path).ok()?;
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    match (info.width, info.height) {
        (1, 1) => Some(None),
        (w, h) if w == edge && h == edge => {
            // Used: the cache's size cap keeps it (`material_maps.touch`).
            if let Ok(f) = std::fs::File::options().append(true).open(path) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
            buf.truncate((w * h * 4) as usize);
            Some(Some(Picture { w, h, rgba: buf }))
        }
        _ => {
            let _ = std::fs::remove_file(path);
            None
        }
    }
}

/// Keep `pic` at `path` (a 1x1 transparent marker for None), through a
/// temporary file so a reader never sees half a PNG.
pub fn write_cached(path: &Path, pic: Option<&Picture>) {
    let blank = Picture {
        w: 1,
        h: 1,
        rgba: vec![0; 4],
    };
    let pic = pic.unwrap_or(&blank);
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let mut data = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut data, pic.w, pic.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let Ok(mut w) = enc.write_header() else {
            return;
        };
        if w.write_image_data(&pic.rgba).is_err() {
            return;
        }
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&tmp, &data).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// `model_thumbnails.thumbnail`: from the disk cache while the model is
/// unchanged, else rendered and written there.
pub fn model_thumbnail(
    index: &AssetIndex,
    rel: &str,
    stamp: &Stamp,
    dir: &Path,
) -> Option<Picture> {
    let path = cache_path(dir, index.root(), rel, stamp, THUMBNAIL_EDGE);
    if let Some(found) = read_cached(&path, THUMBNAIL_EDGE) {
        return found;
    }
    let pic = render_model(index, rel, THUMBNAIL_EDGE);
    write_cached(&path, pic.as_ref());
    pic
}

/// A model's `.png` sidecar, which its tile shows instead when there is one.
pub fn sidecar(index: &AssetIndex, rel: &str) -> Option<String> {
    let stem = rel.rsplit_once('.').map_or(rel, |(s, _)| s);
    let s = format!("{stem}.png");
    index.exists(&s).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pil_thumbnail_sizes() {
        assert_eq!(pil_thumbnail_size(512, 512, 256, 256), Some((256, 256)));
        assert_eq!(pil_thumbnail_size(100, 50, 256, 256), None);
        assert_eq!(pil_thumbnail_size(1000, 300, 256, 256), Some((256, 77)));
        assert_eq!(pil_thumbnail_size(300, 1000, 256, 256), Some((77, 256)));
    }

    #[test]
    fn frame_delays() {
        assert_eq!(frame_seconds(0.0), 0.1);
        assert_eq!(frame_seconds(10.0), 0.1);
        assert_eq!(frame_seconds(15.0), 0.02);
        assert_eq!(frame_seconds(40.0), 0.04);
    }

    #[test]
    fn disk_cache_round_trips() {
        let dir = std::env::temp_dir().join(format!("fio-thumbs-test-{}", std::process::id()));
        let stamp = Stamp::File {
            mtime_ns: 1,
            size: 2,
        };
        let p = cache_path(&dir, Path::new("/p"), "assets/models/a.obj", &stamp, 90);
        assert_ne!(
            p,
            cache_path(
                &dir,
                Path::new("/p"),
                "assets/models/a.obj",
                &Stamp::File {
                    mtime_ns: 1,
                    size: 3
                },
                90
            )
        );
        let pic = Picture {
            w: 90,
            h: 90,
            rgba: (0..90 * 90 * 4).map(|i| i as u8).collect(),
        };
        write_cached(&p, Some(&pic));
        assert_eq!(read_cached(&p, 90), Some(Some(pic)));
        write_cached(&p, None);
        assert_eq!(read_cached(&p, 90), Some(None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
