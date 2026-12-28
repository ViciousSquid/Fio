//! Advanced's material maps, the data side: which brush textures have
//! companion maps and with what parameters, their pixels decoded off the
//! UI thread, the tangent frame brush faces carry for them, and the two
//! knobs the owner asked for (the global parallax scale and a texture LOD
//! bias). Ports of `engine/renderer/hd_high/environment.py`
//! (`_material_for`, `decode_data_image`) and the file rules of
//! `engine/material_maps.py`; checked against
//! the tests below. The GPU side is
//! `hd_material_gpu.rs`, the shading `fs_hd` in `gfx.rs`
//! (`surface.py`'s `_TEXTURED_MAIN` and `fioParallax`).
//!
//! Beside a diffuse texture `<name>.<ext>`:
//!
//! * `<name>_n.{png,webp,jpg}`: a tangent-space normal map, OpenGL
//!   convention (+Y, green, is up in the picture), the surface's height in
//!   alpha (255 highest), or in a separate `<name>_h` image's brightness;
//! * `<name>_m.{png,webp,jpg}`: R ambient occlusion, G roughness,
//!   B metalness, A 1 - emission;
//! * `<name>.mat.json`: `parallax`, the relief's depth in world units
//!   (1.0 when there is a height, else 0), and `emission`, a gain on the
//!   map's emission.
//!
//! A texture is resolved once ([`Materials::sync`] walks the texture
//! table's append-only list of named textures); its maps are decoded on the
//! background pool and uploaded once. Textures without maps shade as
//! before. One that has none has them made from its picture
//! ([`crate::material_gen`], `material_maps.generate`; [`Found::Made`]).

use crate::texture_budget::{trim, Places};
use crate::textures::{bucket_of, image_size, mip_chain, BUCKETS};

/// `hd_graphics.HD_HIGH["parallax"]`: the environment's parallax scale.
pub const PARALLAX_DEFAULT: f32 = 1.0;
/// The largest scale `r_parallax` takes (owner addition).
pub const PARALLAX_MAX: f32 = 4.0;
/// The texture LOD bias range `r_lodbias` takes (wgpu's LOD range).
pub const LOD_BIAS_MAX: f32 = 16.0;

/// `material_maps.IMAGE_EXTENSIONS`.
const IMAGE_EXTENSIONS: [&str; 8] = [
    ".png", ".jpg", ".jpeg", ".webp", ".bmp", ".tga", ".ppm", ".gif",
];
/// The companions' extensions, in the order they are looked for.
pub(crate) const COMPANION_EXTENSIONS: [&str; 3] = [".png", ".webp", ".jpg"];
pub(crate) const SIDECAR_SUFFIX: &str = ".mat.json";

/// `os.path.splitext`: (stem, extension) of the last path component
/// (leading dots are not an extension).
pub(crate) fn splitext(path: &str) -> (&str, &str) {
    let name_at = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let name = &path[name_at..];
    let lead = name.len() - name.trim_start_matches('.').len();
    match name[lead..].rfind('.') {
        Some(i) => path.split_at(name_at + lead + i),
        None => (path, ""),
    }
}

/// `_norm_rel`: forward slashes, no leading `./` or `/`.
fn norm_rel(rel: &str) -> String {
    let mut r = rel.replace('\\', "/");
    while let Some(rest) = r.strip_prefix("./") {
        r = rest.to_string();
    }
    r.trim_start_matches('/').to_string()
}

/// `material_maps.is_tool_texture`: never seen lit in a finished level
/// (nodraw, trigger, clip, gravity, `tools/`, `Dev/` grids, the
/// placeholders): flat by intent.
pub fn is_tool_texture(rel: &str) -> bool {
    let rel = norm_rel(rel).to_lowercase();
    let name = rel.rsplit('/').next().unwrap_or("");
    if rel.starts_with("dev/") || rel.starts_with("tools/") || format!("/{rel}").contains("/dev/") {
        return true;
    }
    if ["nodraw", "trigger", "clip", "gravity"]
        .iter()
        .any(|p| name.starts_with(p))
    {
        return true;
    }
    name == "default.png" || name == "black.jpeg"
}

/// `material_maps.is_companion`: a normal, material, height or emission
/// map, or a sidecar.
pub fn is_companion(rel: &str) -> bool {
    let rel = norm_rel(rel);
    let name = rel.rsplit('/').next().unwrap_or("");
    if name.to_lowercase().ends_with(SIDECAR_SUFFIX) {
        return true;
    }
    let (stem, ext) = splitext(name);
    let stem = stem.to_lowercase();
    IMAGE_EXTENSIONS.contains(&ext.to_lowercase().as_str())
        && ["_n", "_m", "_h", "_e"].iter().any(|s| stem.ends_with(s))
}

/// `material_maps.is_surface_texture`: whether a texture can have maps at
/// all (not a companion, not water's own normal map, not under `cookies/`
/// or `effects/`). A GIF only with a sidecar (`gif_has_sidecar`, asked only
/// for a GIF).
pub fn is_surface_texture(rel: &str, gif_has_sidecar: impl FnOnce() -> bool) -> bool {
    let rel = norm_rel(rel);
    let lower = rel.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or("");
    let ext = splitext(name).1;
    if !IMAGE_EXTENSIONS.contains(&ext) {
        return false;
    }
    if ext == ".gif" && !gif_has_sidecar() {
        return false;
    }
    if is_companion(&rel) || name == "water_normal.png" {
        return false;
    }
    let folders: Vec<&str> = lower.split('/').collect();
    let folders = &folders[..folders.len() - 1];
    !folders.contains(&"cookies") && !folders.contains(&"effects")
}

/// Where a texture's maps come from and its two parameters, as
/// `_material_for` hands them to `_material_decode`.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// Project-relative paths (`assets/...`).
    pub normal: String,
    pub height: Option<String>,
    pub material: String,
    /// The relief's depth in world units (before the global scale).
    pub parallax: f64,
    /// The gain on the map's emission (before `EMISSIVE_GAIN`).
    pub emission: f64,
}

/// What `_material_for` decides for one texture.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// No maps, on purpose (a tool texture, a cookie, an effect, a
    /// companion, not a texture under `assets/`).
    Flat,
    /// No maps beside it: they are generated from the picture
    /// (`crate::material_gen`), without relief.
    Made,
    Maps(Source),
}

/// The sidecar's `parallax` and `emission` as Python reads them:
/// `float(values.get(...))`, both falling back to `(0, 1)` when either does
/// not convert; no height, no parallax. A sidecar that does not parse (or
/// is not an object) counts as empty.
pub fn sidecar_values(sidecar: Option<&[u8]>, has_height: bool) -> (f64, f64) {
    let parsed = sidecar
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|t| fio_json::parse(t).ok());
    let values = match &parsed {
        Some(fio_json::Value::Object(m)) => Some(m),
        _ => None,
    };
    let get = |k: &str, default: f64| match values.and_then(|m| m.get(k)) {
        Some(v) => fio_logic::pystr::py_float_of(v),
        None => Some(default),
    };
    let (parallax, emission) = match (
        get("parallax", if has_height { 1.0 } else { 0.0 }),
        get("emission", 1.0),
    ) {
        (Some(p), Some(e)) => (p, e),
        _ => (0.0, 1.0),
    };
    (if has_height { parallax } else { 0.0 }, emission)
}

/// The sidecar's `scroll` (Rust only): how many times a second the picture
/// goes by, to its right and down. None: it stands still.
pub fn sidecar_scroll(sidecar: &[u8]) -> Option<[f64; 2]> {
    let text = std::str::from_utf8(sidecar).ok()?;
    let fio_json::Value::Object(values) = fio_json::parse(text).ok()? else {
        return None;
    };
    let Some(fio_json::Value::Array(pair)) = values.get("scroll") else {
        return None;
    };
    let mut speed = [0.0; 2];
    for (to, v) in speed.iter_mut().zip(pair) {
        *to = fio_logic::pystr::py_float_of(v).filter(|v| v.is_finite())?;
    }
    (speed != [0.0; 2]).then_some(speed)
}

/// `_material_for` for the texture `key` (`textures/...`, relative to
/// `assets/`): `exists` and `bytes` answer for project-relative paths
/// (loose files or `.fiopak` members).
pub fn find(
    key: &str,
    exists: &mut dyn FnMut(&str) -> bool,
    bytes: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Found {
    let relative = match key.strip_prefix("textures/") {
        Some(r) => r.to_string(),
        None => key.rsplit('/').next().unwrap_or(key).to_string(),
    };
    let base = splitext(key).0.to_string();
    let sidecar = format!("assets/{base}{SIDECAR_SUFFIX}");
    if key.starts_with("textures/")
        && (is_tool_texture(&relative) || !is_surface_texture(&relative, || exists(&sidecar)))
    {
        return Found::Flat;
    }
    let mut companion = |suffix: &str| {
        COMPANION_EXTENSIONS
            .iter()
            .map(|e| format!("assets/{base}{suffix}{e}"))
            .find(|p| exists(p))
    };
    let (Some(normal), Some(material)) = (companion("_n"), companion("_m")) else {
        return Found::Made;
    };
    let height = companion("_h");
    // Without a height there is nothing for parallax to follow.
    let lower = normal.to_lowercase();
    let has_height = height.is_some() || lower.ends_with(".png") || lower.ends_with(".webp");
    let values = if exists(&sidecar) {
        bytes(&sidecar)
    } else {
        None
    };
    let (parallax, emission) = sidecar_values(values.as_deref(), has_height);
    Found::Maps(Source {
        normal,
        height,
        material,
        parallax,
        emission,
    })
}

/// Pillow's `convert('L')` of one colour (ITU-R 601-2, fixed point).
pub fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 19595 + g as u32 * 38470 + b as u32 * 7471 + 0x8000) >> 16) as u8
}

/// A texture's two maps, decoded: both `BUCKETS[bucket]` square (the
/// normal map's size class), with mips, top row first.
pub struct Maps {
    pub bucket: usize,
    pub normal: Vec<Vec<u8>>,
    pub material: Vec<Vec<u8>>,
}

/// `decode_data_image` for both maps: the normal map with the height
/// map's brightness put in its alpha when there is one (scaled to the
/// normal map's size first), each brought to the normal map's size class.
pub fn decode_maps(normal: &[u8], height: Option<&[u8]>, material: &[u8]) -> Option<Maps> {
    let _large = fio_sim::pictures::one_at_a_time(&[normal, height.unwrap_or_default(), material]);
    let mut n = fio_sim::pictures::load(normal).ok()?.into_rgba8();
    let (w, h) = n.dimensions();
    if let Some(hb) = height {
        let hm = fio_sim::pictures::load(hb).ok()?.into_rgba8();
        let hm = if hm.dimensions() == (w, h) {
            hm
        } else {
            image::imageops::resize(&hm, w, h, image::imageops::FilterType::Triangle)
        };
        for (p, q) in n.pixels_mut().zip(hm.pixels()) {
            p.0[3] = luma(q.0[0], q.0[1], q.0[2]);
        }
    }
    maps_from(n, fio_sim::pictures::load(material).ok()?.into_rgba8())
}

/// The two maps `n` and `m` as they are uploaded: both in the normal
/// map's size class, with their mips.
pub fn maps_from(n: image::RgbaImage, m: image::RgbaImage) -> Option<Maps> {
    let (w, h) = n.dimensions();
    let bucket = bucket_of(w, h);
    let side = BUCKETS[bucket];
    let square = |img: image::RgbaImage| {
        if img.dimensions() == (side, side) {
            img
        } else {
            image::imageops::resize(&img, side, side, image::imageops::FilterType::Triangle)
        }
    };
    Some(Maps {
        bucket,
        normal: mip_chain(square(n).into_raw(), side),
        material: mip_chain(square(m).into_raw(), side),
    })
}

/// Maps decoded for diffuse texture `id`, waiting to be uploaded to the
/// place of `item` ([`Materials::places`]).
pub struct Ready {
    pub id: u32,
    pub item: usize,
    pub maps: Maps,
    pub parallax: f32,
    pub emission: f32,
}

/// Texture `id`'s files, read, and the bucket its maps are of by the header
/// (None: they are no pictures).
struct Read {
    id: u32,
    from: Origin,
    bucket: Option<usize>,
}

/// What a worker hands back: files read, or maps decoded.
enum Done {
    Read(Read),
    Maps(Option<Ready>),
}

/// The maps a size class may hold: two layers each, and wgpu's default limit
/// of 256.
pub const MAX_SLOTS: u32 = 128;

/// The files a texture's maps come from, read on the worker thread.
enum Origin {
    Maps {
        normal: Option<fio_sim::assets::Deferred>,
        height: Option<Option<fio_sim::assets::Deferred>>,
        material: Option<fio_sim::assets::Deferred>,
        parallax: f32,
        emission: f32,
    },
    /// The texture's own picture: the maps are made from it. A guessed
    /// height is not worth relief: no parallax.
    Picture(Option<fio_sim::assets::Deferred>),
    /// The same, of an image inside a model.
    Memory(std::sync::Arc<[u8]>),
}

/// The file itself, inflated.
fn finished(file: Option<fio_sim::assets::Deferred>) -> Option<Vec<u8>> {
    file?.finish()
}

fn in_memory(file: Vec<u8>) -> Option<fio_sim::assets::Deferred> {
    Some(fio_sim::assets::Deferred::Ready(file))
}

impl Origin {
    /// Inflate what gives the maps their size, and read that off its header.
    fn read(self, id: u32) -> Read {
        let of = |file: &[u8]| image_size(file).map(|(w, h)| bucket_of(w, h));
        let (from, bucket) = match self {
            Origin::Maps {
                normal,
                height,
                material,
                parallax,
                emission,
            } => {
                let file = finished(normal);
                let bucket = file.as_deref().and_then(of);
                let from = Origin::Maps {
                    normal: file.and_then(in_memory),
                    height,
                    material,
                    parallax,
                    emission,
                };
                (from, bucket)
            }
            Origin::Picture(p) => {
                let file = finished(p);
                let bucket = file.as_deref().and_then(of);
                (Origin::Picture(file.and_then(in_memory)), bucket)
            }
            Origin::Memory(p) => {
                let bucket = of(&p);
                (Origin::Memory(p), bucket)
            }
        };
        Read { id, from, bucket }
    }

    fn made(picture: &[u8]) -> Option<(Maps, f32, f32)> {
        let maps = crate::material_gen::maps_of(picture, &crate::material_gen::cache_dir())?;
        Some((maps, 0.0, 1.0))
    }

    /// The maps, their relief and their emission.
    fn load(self) -> Option<(Maps, f32, f32)> {
        match self {
            Origin::Maps {
                normal,
                height,
                material,
                parallax,
                emission,
            } => {
                let normal = normal?.finish()?;
                let height = match height {
                    Some(h) => Some(h?.finish()?),
                    None => None,
                };
                let maps = decode_maps(&normal, height.as_deref(), &material?.finish()?)?;
                Some((maps, parallax, emission))
            }
            Origin::Picture(p) => Self::made(&p?.finish()?),
            Origin::Memory(p) => Self::made(&p),
        }
    }
}

impl Maps {
    /// No larger than `bucket`.
    pub fn trim(&mut self, bucket: usize) {
        trim(&mut self.normal, bucket);
        trim(&mut self.material, bucket);
        self.bucket = self.bucket.min(bucket);
    }
}

struct Pending {
    rx: std::sync::mpsc::Receiver<Done>,
    left: usize,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Of a batch of files: those read so far.
    read: Vec<Read>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The material maps of the brush textures, resolved once per texture.
pub struct Materials {
    assets: fio_sim::assets::Assets,
    /// How much of the texture table's `named` list has been resolved.
    seen: usize,
    seen_pictures: usize,
    /// Where each texture's maps are kept, by what they may take together:
    /// past it the largest are kept smaller ([`Materials::allow`]).
    pub places: Places,
    /// Per texture id: what was found (None: not a named brush texture).
    pub found: Vec<Option<Found>>,
    pending: Vec<Pending>,
    /// Decoded, in arrival order (the renderer takes a few a frame).
    pub ready: std::collections::VecDeque<Ready>,
}

impl Materials {
    pub fn new(root: &std::path::Path) -> Materials {
        Materials {
            assets: fio_sim::assets::Assets::new(root),
            seen: 0,
            seen_pictures: 0,
            places: Places::new(2, MAX_SLOTS),
            found: Vec::new(),
            pending: Vec::new(),
            ready: Default::default(),
        }
    }

    /// The maps may take `most` together.
    pub fn allow(&mut self, most: u64) {
        // (Two small maps are more to look at than none: down to the least.)
        self.places.allow(most, 0);
        self.settle();
    }

    fn settle(&mut self) {
        let before = self.places.smaller();
        if self.places.settle() && before == 0 {
            fio_sim::pictures::tell(format!(
                "Material maps take the {} they may: the largest are kept smaller than they are (Settings > Advanced)",
                crate::texture_budget::size(self.places.most()),
            ));
        }
    }

    /// Resolve the textures named since the last call (`named`: the
    /// texture table's `(id, asset path)` list, `pictures` its `(id, file)`
    /// list of images inside models, both append-only) and start
    /// decoding the maps of those that have them. Nothing new: one compare.
    pub fn sync(&mut self, named: &[(u32, String)], pictures: &[(u32, std::sync::Arc<[u8]>)]) {
        if self.seen >= named.len() && self.seen_pictures >= pictures.len() {
            return;
        }
        let mut jobs = Vec::new();
        for (id, path) in &named[self.seen..] {
            let key = path.strip_prefix("assets/").unwrap_or(path);
            let assets = std::cell::RefCell::new(&mut self.assets);
            let found = find(key, &mut |p| assets.borrow_mut().exists(p), &mut |p| {
                assets.borrow_mut().bytes(p)
            });
            match &found {
                Found::Maps(s) => jobs.push((
                    *id,
                    Origin::Maps {
                        normal: self.assets.bytes_deferred(&s.normal),
                        height: s.height.as_deref().map(|p| self.assets.bytes_deferred(p)),
                        material: self.assets.bytes_deferred(&s.material),
                        parallax: s.parallax as f32,
                        emission: s.emission as f32,
                    },
                )),
                Found::Made => jobs.push((*id, Origin::Picture(self.assets.bytes_deferred(path)))),
                Found::Flat => {}
            }
            let i = *id as usize;
            if self.found.len() <= i {
                self.found.resize(i + 1, None);
            }
            self.found[i] = Some(found);
        }
        self.seen = named.len();
        for (id, file) in &pictures[self.seen_pictures..] {
            jobs.push((*id, Origin::Memory(file.clone())));
        }
        self.seen_pictures = pictures.len();
        if jobs.is_empty() {
            return;
        }
        self.start(jobs, |(id, from)| Done::Read(from.read(id)));
    }

    /// Do `job` for each of `jobs` on the background pool.
    fn start<J: Send + 'static>(&mut self, jobs: Vec<J>, job: fn(J) -> Done) {
        if jobs.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let left = jobs.len();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("fio-materials".into())
            .spawn(move || {
                fio_par::background(|| {
                    fio_par::map_owned(jobs, 2, |j| {
                        if !stop.load(std::sync::atomic::Ordering::Relaxed) {
                            let _ = tx.send(job(j));
                        }
                    })
                });
            })
            .expect("spawn the material loader");
        self.pending.push(Pending {
            rx,
            left,
            cancel,
            read: Vec::new(),
        });
    }

    fn take(&mut self, block: bool) {
        let mut k = 0;
        // (One batch read is another to decode, at the end of the list.)
        while k < self.pending.len() {
            let p = &mut self.pending[k];
            while p.left > 0 {
                let got = if block {
                    p.rx.recv()
                        .map_err(|_| std::sync::mpsc::TryRecvError::Disconnected)
                } else {
                    p.rx.try_recv()
                };
                match got {
                    Ok(done) => {
                        p.left -= 1;
                        match done {
                            Done::Read(r) => p.read.push(r),
                            // A map that does not decode: the texture stays flat.
                            Done::Maps(r) => self.ready.extend(r),
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => p.left = 0,
                }
            }
            if p.left == 0 && !p.read.is_empty() {
                let read = std::mem::take(&mut p.read);
                self.place(read);
            }
            k += 1;
        }
        self.pending.retain(|p| p.left > 0);
    }

    /// Give the maps of a whole batch their places, by texture id whatever
    /// order they were read in, and decode them for those.
    fn place(&mut self, mut read: Vec<Read>) {
        read.sort_by_key(|r| r.id);
        let mut jobs = Vec::new();
        for r in read {
            // (The class is full: this texture stays flat.)
            if let Some(b) = r.bucket.filter(|&b| !self.places.full(b)) {
                jobs.push((r.id, r.from, self.places.add(b), 0));
            }
        }
        self.settle();
        for j in &mut jobs {
            j.3 = self.places.at(j.2).bucket;
        }
        self.start(jobs, |(id, from, item, bucket)| {
            Done::Maps(from.load().map(|(mut maps, parallax, emission)| {
                maps.trim(bucket);
                Ready {
                    id,
                    item,
                    maps,
                    parallax,
                    emission,
                }
            }))
        });
    }

    /// Take the decodes that have finished.
    pub fn poll(&mut self) {
        self.take(false);
    }

    /// Wait for every decode (scripted runs draw the same frame each time).
    pub fn wait(&mut self) {
        self.take(true);
    }

    pub fn loading(&self) -> bool {
        !self.pending.is_empty()
    }
}

// ---- the tangent frame ------------------------------------------------------

/// A face's axes of u and v: the world vectors one repeat of the texture
/// spans along u and along v (`pu`, `pv` of `_TEXTURED_MAIN`, which takes
/// them per pixel from screen-space derivatives; a face's UVs are affine
/// in its plane, so they are the same everywhere on it and are worked out
/// once per face here). From the face's corners `pts` and their UVs, on
/// the fan triangle with the largest UV area; None for a face whose UVs
/// collapse.
pub fn face_axes(pts: &[[f64; 3]], uvs: &[[f64; 2]]) -> Option<([f64; 3], [f64; 3])> {
    let (p0, t0) = (pts.first()?, uvs.first()?);
    let mut best: Option<(f64, usize)> = None;
    for k in 1..pts.len().min(uvs.len()).saturating_sub(1) {
        let (a, b) = (uvs[k], uvs[k + 1]);
        let det = (a[0] - t0[0]) * (b[1] - t0[1]) - (b[0] - t0[0]) * (a[1] - t0[1]);
        if best.is_none_or(|(d, _)| det.abs() > d.abs()) {
            best = Some((det, k));
        }
    }
    let (det, k) = best?;
    if !(det.abs() > 1e-12) {
        return None;
    }
    let sub = |a: &[f64; 3], b: &[f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let (dp1, dp2) = (sub(&pts[k], p0), sub(&pts[k + 1], p0));
    let (du1, dv1) = (uvs[k][0] - t0[0], uvs[k][1] - t0[1]);
    let (du2, dv2) = (uvs[k + 1][0] - t0[0], uvs[k + 1][1] - t0[1]);
    let pu = [0, 1, 2].map(|i| (dp1[i] * dv2 - dp2[i] * dv1) / det);
    let pv = [0, 1, 2].map(|i| (dp2[i] * du1 - dp1[i] * du2) / det);
    Some((pu, pv))
}

/// An `f32` as IEEE half bits (round to nearest even); None when it does
/// not fit (overflows to infinity, or is not finite).
pub fn f16_bits(x: f32) -> Option<u16> {
    if !x.is_finite() {
        return None;
    }
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let man = b & 0x7f_ffff;
    if exp >= 31 {
        return None;
    }
    if exp <= 0 {
        // Subnormal half (or zero).
        if exp < -10 {
            return Some(sign);
        }
        let m = man | 0x80_0000;
        let shift = (14 - exp) as u32;
        let half = m >> shift;
        let rest = m & ((1 << shift) - 1);
        let mid = 1 << (shift - 1);
        let round = (rest > mid || (rest == mid && half & 1 == 1)) as u32;
        return Some(sign | (half + round) as u16);
    }
    let half = ((exp as u32) << 10) | (man >> 13);
    let rest = man & 0x1fff;
    let round = (rest > 0x1000 || (rest == 0x1000 && half & 1 == 1)) as u32;
    let v = half + round;
    if v >= 0x7c00 {
        return None;
    }
    Some(sign | v as u16)
}

/// Half bits back to `f32` (WGSL's `unpack2x16float`, one half).
pub fn f16_value(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = ((h >> 10) & 0x1f) as i32;
    let man = (h & 0x3ff) as f32;
    sign * if exp == 0 {
        man * 2f32.powi(-24)
    } else {
        (1.0 + man / 1024.0) * 2f32.powi(exp - 15)
    }
}

/// The vertex's three tangent words: `pu` and `pv` as six halves
/// (`pack2x16float`: (pu.x, pu.y), (pu.z, pv.x), (pv.y, pv.z)), stored in
/// `f32` slots bit for bit (never a NaN pattern: a half's exponent is
/// never all ones here). All zero (no normal mapping, no parallax, as
/// Python's `axes` false) for no axes or axes a half cannot hold.
pub fn pack_axes(axes: Option<([f64; 3], [f64; 3])>) -> [f32; 3] {
    let Some((pu, pv)) = axes else {
        return [0.0; 3];
    };
    let h: Option<Vec<u16>> = pu.iter().chain(&pv).map(|&x| f16_bits(x as f32)).collect();
    let Some(h) = h else { return [0.0; 3] };
    let word = |a: u16, b: u16| f32::from_bits(a as u32 | (b as u32) << 16);
    [word(h[0], h[1]), word(h[2], h[3]), word(h[4], h[5])]
}

/// [`pack_axes`] undone (for tests): `(pu, pv)`.
pub fn unpack_axes(w: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let h: Vec<f32> = w
        .iter()
        .flat_map(|x| [x.to_bits() as u16, (x.to_bits() >> 16) as u16])
        .map(f16_value)
        .collect();
    ([h[0], h[1], h[2]], [h[3], h[4], h[5]])
}

// ---- the owner's two knobs ----------------------------------------------------

/// `[Renderer] parallax` (a Rust-only key; Python's scale is the fixed
/// `HD_HIGH["parallax"]`): the global parallax scale, 1 when missing or
/// unreadable, within 0..=[`PARALLAX_MAX`].
pub fn parallax_from_settings(text: &str) -> f32 {
    crate::settings::get_ini(text, "Renderer", "parallax")
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map_or(PARALLAX_DEFAULT, |v| v.clamp(0.0, PARALLAX_MAX))
}

/// `[Renderer] lodbias` (Rust-only): the texture LOD bias, 0 when missing,
/// within +-[`LOD_BIAS_MAX`].
pub fn lod_bias_from_settings(text: &str) -> f32 {
    crate::settings::get_ini(text, "Renderer", "lodbias")
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map_or(0.0, |v| v.clamp(-LOD_BIAS_MAX, LOD_BIAS_MAX))
}

/// A number as the console shows a scale (`1`, `0.5`, `2.25`).
pub fn show(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sidecar_says_how_fast_its_picture_goes_by() {
        let of = |t: &str| sidecar_scroll(t.as_bytes());
        assert_eq!(of(r#"{"scroll": [0.25, -1]}"#), Some([0.25, -1.0]));
        assert_eq!(
            of(r#"{"emission": 2, "scroll": [0, 0.5]}"#),
            Some([0.0, 0.5])
        );
        for still in [
            r#"{"scroll": [0, 0]}"#,
            r#"{"scroll": ["x", 1]}"#,
            r#"{"scroll": 3}"#,
            r#"{"parallax": 1}"#,
            "[1, 2]",
            "not json",
        ] {
            assert_eq!(of(still), None, "{still}");
        }
    }

    /// Six textures with maps beside them, one of which is no picture, and
    /// one more that has none, under `most`: each one's side and its pixels.
    fn loaded(most: u64) -> Vec<(u32, u32, Vec<u8>)> {
        let dir = std::env::temp_dir().join(format!("fio-maps-{}-{most}", std::process::id()));
        let folder = dir.join("assets/textures");
        std::fs::create_dir_all(&folder).unwrap();
        let mut named = vec![(3, "assets/textures/Dev/flat.png".to_string())];
        for (i, side) in [64, 256, 512, 128, 512, 300, 0].into_iter().enumerate() {
            for which in ["n", "m"] {
                let file = folder.join(format!("t{i}_{which}.png"));
                let at = |x: u32, y: u32| image::Luma([(x ^ y) as u8 ^ side as u8]);
                match side {
                    0 => std::fs::write(file, b"no picture").unwrap(),
                    _ => image::GrayImage::from_fn(side, side, at)
                        .save(file)
                        .unwrap(),
                }
            }
            named.push((10 + i as u32, format!("assets/textures/t{i}.png")));
        }
        let mut m = Materials::new(&dir);
        m.allow(most);
        m.sync(&named, &[]);
        m.wait();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!m.loading());
        let mut got: Vec<_> = m.ready.drain(..).collect();
        got.sort_by_key(|r| r.id);
        got.into_iter()
            .map(|r| {
                assert_eq!(m.places.at(r.item).bucket, r.maps.bucket);
                assert_eq!(r.maps.normal.len(), r.maps.material.len());
                (r.id, BUCKETS[r.maps.bucket], r.maps.normal[0].clone())
            })
            .collect()
    }

    #[test]
    fn maps_have_a_total() {
        use crate::texture_budget::layer_bytes;
        let sides = |got: &[(u32, u32, Vec<u8>)]| got.iter().map(|g| g.1).collect::<Vec<_>>();
        let whole = loaded(u64::MAX);
        assert_eq!(sides(&whole), [64, 256, 512, 128, 512, 256]);
        // One of the largest a step down, and the same each time whichever
        // is decoded first.
        let most = 2 * (layer_bytes(0) + layer_bytes(1) + layer_bytes(3) + 3 * layer_bytes(2));
        let less = loaded(most);
        assert_eq!(sides(&less), [64, 256, 512, 128, 256, 256]);
        assert!(less == loaded(most));
        assert!(less[2] == whole[2]);
        // None is left flat for it.
        assert_eq!(sides(&loaded(0)), [64; 6]);
    }

    #[test]
    fn splitext_is_pythons() {
        assert_eq!(splitext("textures/a/b.png"), ("textures/a/b", ".png"));
        assert_eq!(splitext("textures/a.b/c"), ("textures/a.b/c", ""));
        assert_eq!(splitext("x/.hidden"), ("x/.hidden", ""));
        assert_eq!(splitext("x/..a.b"), ("x/..a", ".b"));
        assert_eq!(splitext("a.mat.json"), ("a.mat", ".json"));
    }

    #[test]
    fn halves_round_trip() {
        for x in [
            0.0f32, 1.0, -1.0, 0.5, 512.0, 65504.0, 1e-5, -3.25, 6.1e-5, 1234.567,
        ] {
            let h = f16_bits(x).unwrap();
            let back = f16_value(h);
            assert!((back - x).abs() <= x.abs() * 1e-3 + 6e-8, "{x} -> {back}");
        }
        assert_eq!(f16_bits(1.0), Some(0x3c00));
        assert_eq!(f16_bits(-2.0), Some(0xc000));
        assert_eq!(f16_bits(65504.0), Some(0x7bff));
        assert_eq!(f16_bits(70000.0), None);
        assert_eq!(f16_bits(f32::NAN), None);
        // Ties to even: 2049 lies between 2048 and 2050.
        assert_eq!(f16_value(f16_bits(2049.0).unwrap()), 2048.0);
        assert_eq!(f16_value(f16_bits(2051.0).unwrap()), 2052.0);
    }

    #[test]
    fn axes_pack_without_nan_patterns() {
        let w = pack_axes(Some(([128.0, 0.0, -0.25], [0.0, -64.0, 3.5])));
        assert!(w.iter().all(|x| !x.is_nan()));
        let (pu, pv) = unpack_axes(w);
        assert_eq!(pu, [128.0, 0.0, -0.25]);
        assert_eq!(pv, [0.0, -64.0, 3.5]);
        assert_eq!(
            pack_axes(Some(([1e6, 0.0, 0.0], [0.0, 1.0, 0.0]))),
            [0.0; 3]
        );
        assert_eq!(pack_axes(None), [0.0; 3]);
    }

    /// The axes follow turned, scaled and shifted UVs: moving one `pu`
    /// from a point moves its UV by exactly (1, 0), one `pv` by (0, 1).
    #[test]
    fn axes_follow_the_uv_mapping() {
        let pts = [
            [0.0, 0.0, 10.0],
            [256.0, 0.0, 10.0],
            [256.0, 128.0, 10.0],
            [0.0, 128.0, 10.0],
        ];
        for (angle, scale, shift) in [
            (0.0f64, (1.0, 1.0), (0.0, 0.0)),
            (30.0, (2.0, 0.5), (0.25, -0.1)),
            (90.0, (0.5, 3.0), (7.0, 1.0)),
            (-45.0, (-1.0, 1.0), (0.0, 0.0)),
        ] {
            // An affine UV over the face, as mapview::face_uv makes it.
            let uv = |p: [f64; 3]| {
                let (bu, bv) = (p[0] / 256.0, p[1] / 128.0);
                let (s, c) = angle.to_radians().sin_cos();
                let (x, y) = (bu - 0.5, bv - 0.5);
                let (rx, ry) = (x * c - y * s, x * s + y * c);
                [
                    (rx + 0.5) * scale.0 + shift.0,
                    1.0 - ((ry + 0.5) * scale.1 + shift.1),
                ]
            };
            let uvs: Vec<[f64; 2]> = pts.iter().map(|&p| uv(p)).collect();
            let (pu, pv) = face_axes(&pts, &uvs).unwrap();
            let p = [37.0, 91.0, 10.0];
            let add = |a: [f64; 3], b: [f64; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
            let (u0, u1, u2) = (uv(p), uv(add(p, pu)), uv(add(p, pv)));
            for (got, want) in [
                (u1[0] - u0[0], 1.0),
                (u1[1] - u0[1], 0.0),
                (u2[0] - u0[0], 0.0),
                (u2[1] - u0[1], 1.0),
            ] {
                assert!((got - want).abs() < 1e-9, "angle {angle}: {got} != {want}");
            }
            // In the face's plane.
            assert!(pu[2].abs() < 1e-12 && pv[2].abs() < 1e-12);
        }
        // Collapsed UVs: no axes.
        assert!(face_axes(&pts, &[[0.0, 0.0]; 4]).is_none());
    }

    /// What was found, in words.
    fn spelled(found: &Found) -> String {
        match found {
            Found::Flat => "null".into(),
            Found::Made => "made".into(),
            Found::Maps(s) => format!(
                "{} {:?} {} {:?} {:?}",
                s.normal, s.height, s.material, s.parallax, s.emission
            ),
        }
    }

    /// Every image under `assets/textures` (loose and archived) has maps that
    /// are there, or is known to have none.
    #[test]
    fn stock_textures_have_their_maps() {
        let root = std::path::PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")));
        let index = crate::asset_index::AssetIndex::scan(&root);
        let mut assets = fio_sim::assets::Assets::new(&root);
        let exts = [".png", ".jpg", ".jpeg", ".webp"];
        let (mut maps, mut n) = (0, 0);
        for path in crate::asset_browser::files_under(&index, "assets/textures", &exts, false) {
            let key = &format!("textures/{path}");
            let a = std::cell::RefCell::new(&mut assets);
            let got = find(key, &mut |p| a.borrow_mut().exists(p), &mut |p| {
                a.borrow_mut().bytes(p)
            });
            if let Found::Maps(s) = &got {
                maps += 1;
                for f in [&s.normal, &s.material].into_iter().chain(&s.height) {
                    assert!(assets.exists(f), "{key}: {f}");
                }
                assert!(s.parallax >= 0.0 && s.emission >= 0.0, "{key}");
            }
            n += 1;
        }
        assert!(n > 700 && maps > 200, "{n} textures, {maps} with maps");
    }

    /// Sidecar values written as text or as nothing, a separate
    /// height map, the extension order, a missing material map.
    #[test]
    fn sidecars_are_read() {
        // An assets folder that is only told of.
        let files: std::collections::HashMap<&str, &[u8]> = [
            ("deep.mat.json", &br#"{"parallax": 2.5, "emission": 3}"#[..]),
            (
                "text.mat.json",
                br#"{"parallax": " 0.75 ", "emission": "1e1"}"#,
            ),
            ("flag.mat.json", br#"{"parallax": true, "emission": false}"#),
            ("null.mat.json", br#"{"parallax": null, "emission": 2}"#),
            (
                "bademit.mat.json",
                br#"{"parallax": 2, "emission": "bright"}"#,
            ),
            ("broken.mat.json", br#"{"parallax": 2,"#),
            ("jpgnormal.mat.json", br#"{"parallax": 3}"#),
            ("inf.mat.json", br#"{"parallax": "inf", "emission": 1}"#),
            ("under.mat.json", br#"{"parallax": "1_5", "emission": 1}"#),
            (
                "big.mat.json",
                br#"{"parallax": 12345678901234567890, "emission": 1}"#,
            ),
        ]
        .into_iter()
        .collect();
        let images = [
            "plain.png",
            "plain_n.png",
            "plain_m.png",
            "deep.png",
            "deep_n.webp",
            "deep_m.webp",
            "text.png",
            "text_n.png",
            "text_m.png",
            "flag.png",
            "flag_n.png",
            "flag_m.png",
            "null.png",
            "null_n.png",
            "null_m.png",
            "bademit.png",
            "bademit_n.png",
            "bademit_m.png",
            "broken.png",
            "broken_n.png",
            "broken_m.png",
            "jpgnormal.png",
            "jpgnormal_n.jpg",
            "jpgnormal_m.jpg",
            "sep.jpg",
            "sep_n.jpg",
            "sep_m.png",
            "sep_h.png",
            "order.png",
            "order_n.jpg",
            "order_n.webp",
            "order_n.png",
            "order_m.jpg",
            "onlyn.png",
            "onlyn_n.png",
            "inf.png",
            "inf_n.png",
            "inf_m.png",
            "under.png",
            "under_n.png",
            "under_m.png",
            "big.png",
            "big_n.png",
            "big_m.png",
        ];
        let exists = |p: &str| {
            let Some(name) = p.strip_prefix("assets/textures/v/") else {
                return [
                    "assets/textures/nodraw.png",
                    "assets/textures/nodraw_n.png",
                    "assets/textures/nodraw_m.png",
                    "assets/textures/cookies/c.png",
                    "assets/textures/cookies/c_n.png",
                    "assets/textures/cookies/c_m.png",
                ]
                .contains(&p);
            };
            images.contains(&name) || files.contains_key(name)
        };
        // Normal, height and material map, parallax, emission.
        for (key, want) in [
            (
                "cookies/c.png",
                "null",
            ),
            (
                "nodraw.png",
                "null",
            ),
            (
                "v/bademit.png",
                "assets/textures/v/bademit_n.png None assets/textures/v/bademit_m.png 0.0 1.0",
            ),
            (
                "v/big.png",
                "assets/textures/v/big_n.png None assets/textures/v/big_m.png 1.2345678901234567e19 1.0",
            ),
            (
                "v/broken.png",
                "assets/textures/v/broken_n.png None assets/textures/v/broken_m.png 1.0 1.0",
            ),
            (
                "v/deep.png",
                "assets/textures/v/deep_n.webp None assets/textures/v/deep_m.webp 2.5 3.0",
            ),
            (
                "v/flag.png",
                "assets/textures/v/flag_n.png None assets/textures/v/flag_m.png 1.0 0.0",
            ),
            (
                "v/inf.png",
                "assets/textures/v/inf_n.png None assets/textures/v/inf_m.png inf 1.0",
            ),
            (
                "v/jpgnormal.png",
                "assets/textures/v/jpgnormal_n.jpg None assets/textures/v/jpgnormal_m.jpg 0.0 1.0",
            ),
            (
                "v/null.png",
                "assets/textures/v/null_n.png None assets/textures/v/null_m.png 0.0 1.0",
            ),
            (
                "v/onlyn.png",
                "made",
            ),
            (
                "v/order.png",
                "assets/textures/v/order_n.png None assets/textures/v/order_m.jpg 1.0 1.0",
            ),
            (
                "v/plain.png",
                "assets/textures/v/plain_n.png None assets/textures/v/plain_m.png 1.0 1.0",
            ),
            (
                "v/sep.jpg",
                r#"assets/textures/v/sep_n.jpg Some("assets/textures/v/sep_h.png") assets/textures/v/sep_m.png 1.0 1.0"#,
            ),
            (
                "v/text.png",
                "assets/textures/v/text_n.png None assets/textures/v/text_m.png 0.75 10.0",
            ),
            (
                "v/under.png",
                "assets/textures/v/under_n.png None assets/textures/v/under_m.png 15.0 1.0",
            ),
        ] {
            let key = format!("textures/{key}");
            let got = find(&key, &mut |p| exists(p), &mut |p| {
                p.strip_prefix("assets/textures/v/")
                    .and_then(|n| files.get(n))
                    .map(|b| b.to_vec())
            });
            assert_eq!(spelled(&got), want, "{key}");
        }
    }

    #[test]
    fn which_files_are_tools_and_surfaces() {
        for name in [
            "Tools/x.png",
            "a/dev/x.png",
            "Dev/256.jpg",
            "Black.JPEG",
            "default.png",
            "clip.png",
            "gravity_up.png",
            "sub/nodrawish.png",
        ] {
            assert!(
                is_tool_texture(name) && is_surface_texture(name, || false),
                "{name}"
            );
        }
        // Walls and the like.
        for name in [
            "./x.png",
            "Stone_09-512x512.png",
            "devx/y.png",
            "effects.png",
            "x.TGA",
        ] {
            assert!(
                !is_tool_texture(name) && is_surface_texture(name, || false),
                "{name}"
            );
        }
        // No surface: effects, cookies, and the maps of others.
        for name in [
            "a/Effects/x.png",
            "cookies/x.png",
            "water_normal.png",
            "x_N.PNG",
            "x_e.png",
            "x_h.jpg",
            "x_m.webp",
            "x.mat.json",
            "x.txt",
        ] {
            assert!(
                !is_tool_texture(name) && !is_surface_texture(name, || false),
                "{name}"
            );
        }
        for (c, want) in [
            ([0; 3], 0),
            ([255; 3], 255),
            ([255, 0, 0], 76),
            ([0, 255, 0], 150),
            ([0, 0, 255], 29),
            ([12, 200, 77], 130),
        ] {
            assert_eq!(luma(c[0], c[1], c[2]), want, "{c:?}");
        }
    }

    /// A stock texture's maps decode at their size class, the height in
    /// the normal map's alpha, and a separate height map's brightness
    /// replaces it.
    #[test]
    fn maps_decode_with_height_in_alpha() {
        let root = std::path::PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")));
        let mut assets = fio_sim::assets::Assets::new(&root);
        let n = assets
            .bytes("assets/textures/Stone_09-512x512_n.webp")
            .unwrap();
        let m = assets
            .bytes("assets/textures/Stone_09-512x512_m.webp")
            .unwrap();
        let maps = decode_maps(&n, None, &m).unwrap();
        assert_eq!(BUCKETS[maps.bucket], 512);
        assert_eq!(maps.normal.len(), 10);
        assert_eq!(maps.normal[0].len(), 512 * 512 * 4);
        let raw = fio_sim::pictures::load(&n).unwrap().into_rgba8();
        assert_eq!(&maps.normal[0][..4096], &raw.as_raw()[..4096]);
        // Relief: the alpha is not flat.
        let alphas: std::collections::BTreeSet<u8> =
            maps.normal[0].chunks(4).map(|p| p[3]).collect();
        assert!(alphas.len() > 32);
        // A separate height map (here the material map's picture).
        let with_h = decode_maps(&n, Some(&m), &m).unwrap();
        let mraw = fio_sim::pictures::load(&m).unwrap().into_rgba8();
        for (p, q) in with_h.normal[0].chunks(4).zip(mraw.pixels()).step_by(997) {
            assert_eq!(p[3], luma(q.0[0], q.0[1], q.0[2]));
        }
    }

    #[test]
    fn knobs_from_settings() {
        assert_eq!(parallax_from_settings(""), 1.0);
        assert_eq!(parallax_from_settings("[Renderer]\nparallax = 2.5\n"), 2.5);
        assert_eq!(
            parallax_from_settings("[Renderer]\nparallax = 99\n"),
            PARALLAX_MAX
        );
        assert_eq!(parallax_from_settings("[Renderer]\nparallax = -1\n"), 0.0);
        assert_eq!(parallax_from_settings("[Renderer]\nparallax = nan\n"), 1.0);
        assert_eq!(lod_bias_from_settings("[Renderer]\nlodbias = -3\n"), -3.0);
        assert_eq!(lod_bias_from_settings("[Renderer]\nlodbias = 40\n"), 16.0);
        assert_eq!(lod_bias_from_settings("[Renderer]\nlodbias = x\n"), 0.0);
        assert_eq!(show(1.0), "1");
        assert_eq!(show(0.5), "0.5");
        assert_eq!(show(-0.0), "0");
        assert_eq!(show(2.125), "2.125");
    }
}
