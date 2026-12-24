//! The sky panorama as the 3D view is told it each frame, GPU-free.
//!
//! * Which panorama is wanted: the map's (the primary PlayerStart's
//!   `sky_image`), or in Play a sky cycle's moment (`engine/qt_game_view.py`,
//!   the lines that call `set_background_image` / `set_background_blend`).
//! * How it is shown: a sky never snaps ([`SkyFade`], `engine/sky_fade.py`):
//!   it fades in over the clear colour, out to it, and into another.
//! * The panoramas themselves ([`Panoramas`]): decoded off the frame's
//!   thread, as `core/sky_blend.py` decodes a cycle's, and kept while
//!   wanted; what a panorama gives the Advanced renderer's sky light
//!   ([`panorama_irradiance`]) is measured with it.
//!
//! The sky pass (`passes/sky.rs`) uploads what this holds and draws it.
//! [`SkyView::version`] moves only when what the pass shows changes.

use std::collections::HashMap;
use std::sync::{mpsc, Arc};

use fio_json::Value;
use fio_world::World;

/// `sky_fade.FADE_SECONDS`: how long a sky takes to fade in, out, or into
/// another.
pub const FADE_SECONDS: f64 = 1.5;
/// `sky_fade.MAX_STEP`: the most of a second one call moves a fade on.
pub const MAX_STEP: f64 = 1.0 / 30.0;
/// `ForwardRenderer.SKY_CUBEMAP_SIZE` (and HD_High's): texels a face of
/// the sky's cube map.
pub const CUBE_SIZE: u32 = 384;

/// `[Renderer] sky_cubemap_size` as the renderers read it: an int (else
/// the default), within 64..2048.
pub fn read_cube_size(ini: &str) -> u32 {
    let v = crate::settings::get_ini(ini, "Renderer", "sky_cubemap_size")
        .map_or(Some(CUBE_SIZE as i64), |v| fio_geometry::py::py_int_str(&v))
        .unwrap_or(CUBE_SIZE as i64);
    v.clamp(64, 2048) as u32
}

/// `SkyFade`: the base panorama, the one fading in over it and how far,
/// and the base's opacity over the clear colour.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyFade {
    pub seconds: f64,
    /// The panorama drawn ("": none).
    pub base: String,
    /// How much of it is seen over the clear colour.
    pub opacity: f64,
    /// The panorama fading in over it, or "".
    pub next: String,
    /// How far (0..1).
    pub blend: f64,
    last: Option<f64>,
}

impl Default for SkyFade {
    fn default() -> Self {
        SkyFade {
            seconds: FADE_SECONDS,
            base: String::new(),
            opacity: 0.0,
            next: String::new(),
            blend: 0.0,
            last: None,
        }
    }
}

impl SkyFade {
    /// `steady`: nothing is fading (the wanted sky is simply shown).
    pub fn steady(&self) -> bool {
        self.next.is_empty() && self.opacity == if self.base.is_empty() { 0.0 } else { 1.0 }
    }

    /// `adopt(target)`: take `target` as the base at once (a sky cycle's
    /// own fade ended on it).
    pub fn adopt(&mut self, target: &str) {
        if self.next.is_empty() {
            self.base = target.trim().to_string();
        }
    }

    /// `snap(target)`: show `target` at once, with no fade.
    pub fn snap(&mut self, target: &str) {
        self.base = target.trim().to_string();
        self.opacity = if self.base.is_empty() { 0.0 } else { 1.0 };
        self.next.clear();
        self.blend = 0.0;
        self.last = None;
    }

    /// `update(target, base_ready, next_ready)` at clock `now` (seconds):
    /// move the fades on toward `target` ("": no sky).
    pub fn update(&mut self, target: &str, now: f64, base_ready: bool, next_ready: bool) {
        let target = target.trim();
        let step = match self.last {
            None => 0.0,
            Some(last) => (now - last).clamp(0.0, MAX_STEP),
        };
        self.last = Some(now);
        let amount = if self.seconds > 0.0 {
            step / self.seconds
        } else {
            1.0
        };
        if !self.next.is_empty() {
            if target == self.next {
                if next_ready {
                    self.blend = (self.blend + amount).min(1.0);
                }
                if self.blend >= 1.0 {
                    self.base = std::mem::take(&mut self.next);
                    self.blend = 0.0;
                }
            } else {
                // Wanted no longer: back out of the fade from where it is.
                self.blend = (self.blend - amount).max(0.0);
                if self.blend <= 0.0 {
                    self.next.clear();
                    self.blend = 0.0;
                }
            }
        } else if !target.is_empty() && !self.base.is_empty() && target != self.base {
            if self.opacity > 0.0 {
                self.next = target.to_string();
                self.blend = 0.0;
            } else {
                self.base = target.to_string();
            }
        }
        if !target.is_empty() {
            if self.base.is_empty() {
                self.base = target.to_string();
                self.opacity = 0.0;
            }
            if base_ready {
                self.opacity = (self.opacity + amount).min(1.0);
            }
        } else if self.next.is_empty() {
            self.opacity = (self.opacity - amount).max(0.0);
            if self.opacity <= 0.0 {
                self.base.clear();
            }
        }
    }
}

/// One decoded panorama: RGBA8, top row first (straight up), and what the
/// Advanced renderer measures of it (`_sky_measure`).
#[derive(Clone)]
pub struct Panorama {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// `(up, side, down, mean)` linear sky light ([`panorama_irradiance`]).
    pub light: [[f64; 3]; 4],
    /// The light its clouds have, once clouds are wanted over it: then its
    /// alpha is where it is sky ([`crate::clouds::measure`]).
    pub clouds: Option<crate::clouds::Light>,
}

impl Panorama {
    fn measured(mut self) -> Panorama {
        self.clouds = Some(crate::clouds::measure(
            &mut self.rgba,
            self.width,
            self.height,
        ));
        self
    }
}

enum Slot {
    Decoding,
    Ready(Arc<Panorama>),
    Failed,
}

/// The panoramas the sky wants, decoded on a thread of their own (never on
/// the frame's), kept while wanted.
pub struct Panoramas {
    assets: Option<fio_sim::assets::Assets>,
    slots: HashMap<String, Slot>,
    tx: mpsc::Sender<(String, Option<Panorama>)>,
    rx: mpsc::Receiver<(String, Option<Panorama>)>,
    /// Decode where asked (scripted runs: every run draws the same frame).
    pub wait: bool,
    /// Clouds are drawn over them: each is measured for that, on the same
    /// thread (nothing is while there are none).
    pub measure: bool,
    /// The one decoded before that and now being measured.
    measuring: Option<String>,
    /// Bumped when a panorama arrives or is let go.
    pub version: u64,
}

impl Default for Panoramas {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Panoramas {
            assets: None,
            slots: HashMap::new(),
            tx,
            rx,
            wait: false,
            measure: false,
            measuring: None,
            version: 0,
        }
    }
}

impl Panoramas {
    /// Read assets under `root` (loose or `.fiopak`).
    pub fn set_root(&mut self, root: &std::path::Path) {
        self.assets = Some(fio_sim::assets::Assets::new(root));
        self.slots.clear();
        self.version += 1;
    }

    /// The panorama `path`, once decoded.
    pub fn get(&self, path: &str) -> Option<&Arc<Panorama>> {
        match self.slots.get(path) {
            Some(Slot::Ready(p)) => Some(p),
            _ => None,
        }
    }

    /// Whether `path` is decoded or will never be (`background_ready`: a
    /// fade does not wait for a picture that cannot come).
    pub fn settled(&self, path: &str) -> bool {
        matches!(self.slots.get(path), Some(Slot::Ready(_) | Slot::Failed))
    }

    /// Whether any decode is still running.
    pub fn loading(&self) -> bool {
        self.measuring.is_some() || self.slots.values().any(|s| matches!(s, Slot::Decoding))
    }

    /// Keep exactly the panoramas in `wanted`, starting the decodes not yet
    /// asked for, and take the ones that have finished.
    pub fn want(&mut self, wanted: &[&str]) {
        let before = self.slots.len();
        self.slots
            .retain(|p, s| wanted.contains(&p.as_str()) || matches!(s, Slot::Failed));
        if self.slots.len() != before {
            self.version += 1;
        }
        for &path in wanted {
            if path.is_empty() || self.slots.contains_key(path) {
                continue;
            }
            let Some(bytes) = self.read(path) else {
                eprintln!(
                    "[Renderer] Missing sky image: {}",
                    fio_format::user_files::said(path)
                );
                self.slots.insert(path.to_string(), Slot::Failed);
                continue;
            };
            self.slots.insert(path.to_string(), Slot::Decoding);
            let measure = self.measure;
            self.work(path, move || decode(&bytes, measure));
        }
        // Clouds switched on over a picture that is here already.
        if self.measure && self.measuring.is_none() {
            let bare = self.slots.iter().find_map(|(path, s)| match s {
                Slot::Ready(p) if p.clouds.is_none() => Some((path.clone(), p.clone())),
                _ => None,
            });
            if let Some((path, p)) = bare {
                self.work(&path, move || Some(Panorama::clone(&p).measured()));
                self.measuring = Some(path);
            }
        }
        while let Ok((path, got)) = self.rx.try_recv() {
            let measured = self.measuring.as_ref() == Some(&path);
            if measured {
                self.measuring = None;
            }
            match self.slots.get(&path) {
                Some(Slot::Decoding) => {}
                Some(Slot::Ready(_)) if measured => {}
                _ => continue,
            }
            let slot = match got {
                Some(p) => Slot::Ready(Arc::new(p)),
                None => {
                    eprintln!(
                        "[Renderer] Could not load sky panorama '{}'",
                        fio_format::user_files::said(&path)
                    );
                    Slot::Failed
                }
            };
            self.slots.insert(path, slot);
            self.version += 1;
        }
    }

    /// Have `make` make panorama `path`: on a thread of its own, or here
    /// where runs are scripted.
    fn work(&self, path: &str, make: impl FnOnce() -> Option<Panorama> + Send + 'static) {
        let (tx, path) = (self.tx.clone(), path.to_string());
        if self.wait {
            let _ = tx.send((path, make()));
            return;
        }
        std::thread::Builder::new()
            .name("fio-sky-decode".into())
            .spawn(move || {
                let _ = tx.send((path, make()));
            })
            .expect("spawn the sky decoder");
    }

    /// The bytes of `path` (`sky_source`): a file of the project. (Python
    /// also reads one elsewhere on the disk: a map from a stranger could
    /// have named it, and nobody else has it.)
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let normal = path.replace('\\', "/");
        if normal.starts_with("//") || normal.contains("://") {
            return None;
        }
        self.assets.as_mut()?.bytes(&normal)
    }
}

/// Decode a panorama (`Image.open(source).convert("RGBA")`) and measure it,
/// for `clouds` over it too.
fn decode(bytes: &[u8], clouds: bool) -> Option<Panorama> {
    let img = fio_sim::pictures::load(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    let rgba = img.into_raw();
    let light = panorama_irradiance(&rgba, width, height);
    let p = Panorama {
        width,
        height,
        rgba,
        light,
        clouds: None,
    };
    Some(if clouds { p.measured() } else { p })
}

/// `hd_graphics.panorama_irradiance` of the panorama as `_sky_measure`
/// takes it (scaled to 64 x 32 first): `(up, side, down, mean)`.
pub fn panorama_irradiance(rgba: &[u8], width: u32, height: u32) -> [[f64; 3]; 4] {
    let small = crate::pil_resize::bicubic_rgb(rgba, width, height, 64, 32);
    irradiance_of_pixels(&small, 64, 32)
}

/// `panorama_irradiance(pixels)` for an RGB8 image `w` x `h`, top row
/// first: 16 x 8 block means of its linear light, then
/// [`irradiance_from_texels`].
pub fn irradiance_of_pixels(rgb: &[u8], w: usize, h: usize) -> [[f64; 3]; 4] {
    let lin: Vec<f64> = (0..256).map(|v| (v as f64 / 255.0).powf(2.2)).collect();
    // np.linspace(0, n, k).astype(int)
    let edges = |n: usize, k: usize| -> Vec<usize> {
        (0..k)
            .map(|i| (n as f64 * i as f64 / (k - 1) as f64) as usize)
            .collect()
    };
    let rows = edges(h, 9);
    let cols = edges(w, 17);
    let mut texels = [[[0.0f64; 3]; 16]; 8];
    for j in 0..8 {
        let (r0, r1) = (rows[j], rows[j + 1].max(rows[j] + 1));
        for i in 0..16 {
            let (c0, c1) = (cols[i], cols[i + 1].max(cols[i] + 1));
            // block.reshape(-1, 3).mean(axis=0): a reduction across rows,
            // which NumPy adds one row after another (no pairwise sum).
            let mut vals: [Vec<f64>; 3] = Default::default();
            for y in r0..r1.min(h) {
                for x in c0..c1.min(w) {
                    for c in 0..3 {
                        vals[c].push(lin[rgb[(y * w + x) * 3 + c] as usize]);
                    }
                }
            }
            for c in 0..3 {
                let n = vals[c].len().max(1);
                texels[j][i][c] = sequential_sum(&vals[c]) / n as f64;
            }
        }
    }
    irradiance_from_texels(&texels)
}

/// NumPy's pairwise summation (`pairwise_sum`, blocks of 8 below 128).
fn pairwise_sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        let mut s = 0.0;
        for v in a {
            s += v;
        }
        s
    } else if n <= 128 {
        let mut r = [0.0f64; 8];
        r.copy_from_slice(&a[..8]);
        let mut i = 8;
        while i < n - (n % 8) {
            for k in 0..8 {
                r[k] += a[i + k];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        res
    } else {
        let mut n2 = n / 2;
        n2 -= n2 % 8;
        pairwise_sum(&a[..n2]) + pairwise_sum(&a[n2..])
    }
}

/// `irradiance_from_texels`: `(up, side, down, mean)` from an 8 x 16
/// linear equirectangular image.
pub fn irradiance_from_texels(texels: &[[[f64; 3]; 16]; 8]) -> [[f64; 3]; 4] {
    let pi = std::f64::consts::PI;
    let mut dir = [[[0.0f64; 3]; 16]; 8];
    let mut solid = [[0.0f64; 16]; 8];
    for j in 0..8 {
        let v = (j as f64 + 0.5) / 8.0;
        let elevation = (0.5 - v) * pi;
        for i in 0..16 {
            let u = (i as f64 + 0.5) / 16.0;
            let phi = (u - 0.5) * 2.0 * pi;
            dir[j][i] = [
                elevation.cos() * phi.sin(),
                elevation.sin() * 1.0,
                -elevation.cos() * phi.cos(),
            ];
            solid[j][i] = elevation.cos() * 1.0;
        }
    }
    let irradiance = |n: [f64; 3]| -> [f64; 3] {
        let mut weight = [[0.0f64; 16]; 8];
        for j in 0..8 {
            for i in 0..16 {
                let d = dir[j][i];
                let c = (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]).max(0.0);
                weight[j][i] = c * solid[j][i];
            }
        }
        let wsum = pairwise_sum(&weight.iter().flatten().copied().collect::<Vec<_>>());
        let mut out = [0.0; 3];
        for (c, o) in out.iter_mut().enumerate() {
            let terms: Vec<f64> = (0..8)
                .flat_map(|j| (0..16).map(move |i| (j, i)))
                .map(|(j, i)| texels[j][i][c] * weight[j][i])
                .collect();
            *o = sum_axes01(&terms) / wsum.max(1e-9);
        }
        out
    };
    let up = irradiance([0.0, 1.0, 0.0]);
    let sides = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ]
    .map(irradiance);
    let mut side = [0.0; 3];
    for c in 0..3 {
        // sum(generator) starts at 0: ((0 + a) + b) + c ...
        let mut s = 0.0;
        for v in &sides {
            s += v[c];
        }
        side[c] = s / 4.0;
    }
    let down = irradiance([0.0, -1.0, 0.0]);
    let ssum = pairwise_sum(&solid.iter().flatten().copied().collect::<Vec<_>>());
    let mut mean = [0.0; 3];
    for (c, m) in mean.iter_mut().enumerate() {
        let terms: Vec<f64> = (0..8)
            .flat_map(|j| (0..16).map(move |i| (j, i)))
            .map(|(j, i)| texels[j][i][c] * solid[j][i])
            .collect();
        *m = sum_axes01(&terms) / ssum.max(1e-9);
    }
    [up, side, down, mean]
}

/// `(a * w[..., None]).sum(axis=(0, 1))` over an 8 x 16 grid for one
/// channel, in NumPy's order: the channel axis is kept, so the 128 values
/// are added one after another (checked against NumPy).
fn sum_axes01(terms: &[f64]) -> f64 {
    sequential_sum(terms)
}

/// `((0 + a) + b) + ...`.
fn sequential_sum(a: &[f64]) -> f64 {
    let mut s = 0.0;
    for v in a {
        s += v;
    }
    s
}

/// The map's panorama (`sky_image_path_from_map`): the primary start's
/// `sky_image`, else the earliest-created start's, else any other start's.
pub fn map_sky_image(world: &World) -> String {
    let t = &world.things;
    let rows: Vec<usize> = (0..t.len())
        .filter(|&r| &*t.kind[r] == "playerstart")
        .collect();
    let sky = |r: usize| match t.props[r].get("sky_image") {
        Some(Value::Str(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    };
    let primary = fio_sim::session::pick_start(world).map(|s| s.row);
    if let Some(v) = primary.and_then(sky) {
        return v;
    }
    let key = |r: usize| match t.props[r].get("creation_index") {
        Some(Value::Int(c)) => (0, *c, r),
        _ => (1, 0, r),
    };
    let earliest = rows.iter().copied().min_by_key(|&r| key(r));
    let mut ordered: Vec<usize> = earliest.into_iter().collect();
    ordered.extend(
        rows.iter()
            .copied()
            .filter(|&r| Some(r) != primary && Some(r) != earliest),
    );
    ordered.into_iter().find_map(sky).unwrap_or_default()
}

/// What the sky pass draws this frame (`set_background_image`,
/// `set_background_opacity`, `set_background_blend`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkyFrame {
    /// The base panorama ("": no sky).
    pub base: String,
    pub opacity: f32,
    /// The panorama fading in over it, when it is decoded; else "".
    pub next: String,
    pub blend: f32,
    /// The panorama an exposure is measured from (a sky cycle's first).
    pub exposure_sky: String,
}

/// The sky of the 3D view: the fade, the panoramas, and the frame the sky
/// pass draws.
#[derive(Default)]
pub struct SkyView {
    pub fade: SkyFade,
    pub panoramas: Panoramas,
    /// The clouds' noise, for the renderer to take.
    pub noise: crate::clouds::Making,
    /// `[Renderer] sky_cubemap_size` (0: [`CUBE_SIZE`]).
    pub cube_size: u32,
    pub frame: SkyFrame,
    /// Moves when [`SkyView::frame`] or a panorama it names changes.
    pub version: u64,
    cycle_next: String,
    seen: Option<(SkyFrame, u64)>,
    started: Option<std::time::Instant>,
}

impl SkyView {
    /// The cube map's size a face.
    pub fn cube_size(&self) -> u32 {
        if self.cube_size == 0 {
            CUBE_SIZE
        } else {
            self.cube_size
        }
    }

    /// Whether the sky is still changing on its own (a fade, a decode):
    /// the view is drawn again until it settles.
    pub fn animating(&self) -> bool {
        !self.fade.steady() || self.panoramas.loading() || self.noise.busy()
    }

    /// The frame's sky, from the map and, in Play, its sky cycle. A few
    /// compares when nothing moved.
    pub fn sync(
        &mut self,
        world: &World,
        session: Option<&fio_sim::session::PlaySession>,
        map_sky: &str,
    ) {
        let now = self
            .started
            .get_or_insert_with(std::time::Instant::now)
            .elapsed()
            .as_secs_f64();
        self.sync_at(world, session, map_sky, now);
    }

    /// [`SkyView::sync`] at clock `now` (seconds).
    pub fn sync_at(
        &mut self,
        _world: &World,
        session: Option<&fio_sim::session::PlaySession>,
        map_sky: &str,
        now: f64,
    ) {
        let cycle = session.and_then(|s| s.sky_cycle.frame());
        let wanted = match cycle {
            Some(c) if !c.sky.is_empty() => c.sky.clone(),
            _ => map_sky.to_string(),
        };
        let wanted = wanted.trim().to_string();
        if cycle.is_some() {
            if self.fade.steady() && wanted != self.fade.base && wanted == self.cycle_next {
                self.fade.adopt(&wanted);
            }
        }
        self.cycle_next = cycle.map(|c| c.next_sky.clone()).unwrap_or_default();
        // A scripted run (its panoramas decoded where asked) draws the same
        // frame every time: its sky is shown at once, not faded in.
        if self.panoramas.wait && self.fade.steady() && wanted != self.fade.base {
            self.fade.snap(&wanted);
        }
        let base_ready = self.fade.base.is_empty() || self.panoramas.settled(&self.fade.base);
        let next_ready = !self.frame.next.is_empty();
        self.fade.update(&wanted, now, base_ready, next_ready);
        // What the renderer is told to fade in, and to have ready.
        let (next, blend, preload, exposure): (String, f64, Vec<String>, String) =
            if !self.fade.next.is_empty() {
                (
                    self.fade.next.clone(),
                    self.fade.blend,
                    Vec::new(),
                    String::new(),
                )
            } else if let Some(c) = cycle.filter(|c| self.fade.steady() && self.fade.base == c.sky)
            {
                (
                    c.next_sky.clone(),
                    c.blend,
                    c.preload.clone(),
                    c.exposure_sky.clone(),
                )
            } else {
                (String::new(), 0.0, Vec::new(), String::new())
            };
        let base = self.fade.base.clone();
        let mut wanted_set: Vec<&str> = vec![base.as_str(), next.as_str()];
        wanted_set.extend(preload.iter().map(String::as_str));
        wanted_set.push(exposure.as_str());
        wanted_set.retain(|p| !p.is_empty());
        self.panoramas.want(&wanted_set);
        // `set_background_blend`: the fade is drawn once its panorama is in.
        let ready = !next.is_empty() && next != base && self.panoramas.get(&next).is_some();
        let frame = SkyFrame {
            opacity: if base.is_empty() {
                0.0
            } else {
                self.fade.opacity.clamp(0.0, 1.0) as f32
            },
            base,
            next: if ready { next } else { String::new() },
            blend: if ready {
                blend.clamp(0.0, 1.0) as f32
            } else {
                0.0
            },
            exposure_sky: exposure,
        };
        let key = (frame, self.panoramas.version);
        if self.seen.as_ref() != Some(&key) {
            self.frame = key.0.clone();
            self.seen = Some(key);
            self.version += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sky_fades_in_then_into_another_then_out() {
        let mut f = SkyFade::default();
        f.update("a", 0.0, true, true);
        assert_eq!((f.base.as_str(), f.opacity), ("a", 0.0));
        let mut t = 0.0;
        for _ in 0..45 {
            t += 1.0 / 30.0;
            f.update("a", t, true, true);
        }
        assert!(f.steady() && (f.opacity - 1.0).abs() < 1e-12);
        f.update("b", t + 0.01, true, true);
        assert_eq!(f.next, "b");
        // A long frame moves the fade on by at most MAX_STEP.
        f.update("b", t + 10.0, true, true);
        assert!((f.blend - MAX_STEP / FADE_SECONDS).abs() < 1e-12);
        t += 10.0;
        for _ in 0..50 {
            t += 1.0 / 30.0;
            f.update("b", t, true, true);
        }
        assert_eq!((f.base.as_str(), f.next.as_str()), ("b", ""));
        for _ in 0..50 {
            t += 1.0 / 30.0;
            f.update("", t, true, true);
        }
        assert_eq!((f.base.as_str(), f.opacity), ("", 0.0));
        assert!(f.steady());
    }

    #[test]
    fn a_fade_waits_for_its_panorama() {
        let mut f = SkyFade::default();
        f.update("a", 0.0, false, true);
        f.update("a", 0.03, false, true);
        assert_eq!(f.opacity, 0.0);
        f.update("a", 0.06, true, true);
        assert!(f.opacity > 0.0);
    }

    #[test]
    fn cube_size_setting() {
        assert_eq!(read_cube_size(""), 384);
        assert_eq!(read_cube_size("[Renderer]\nsky_cubemap_size = 512\n"), 512);
        assert_eq!(
            read_cube_size("[Renderer]\nsky_cubemap_size = 9000\n"),
            2048
        );
        assert_eq!(read_cube_size("[Renderer]\nsky_cubemap_size = 10\n"), 64);
        assert_eq!(read_cube_size("[Renderer]\nsky_cubemap_size = big\n"), 384);
    }
}
