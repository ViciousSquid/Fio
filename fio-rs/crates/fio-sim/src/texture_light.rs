//! Lights that take their colour from a (usually animated) texture, and the
//! clock Play's animated textures show their frames by.
//!
//! Python reference: `engine/texture_light.py` (`mean_colour`,
//! `frame_colours`, `region_of`, `gain_of`, `tinted`, `TextureLights`) and the
//! parts of `engine/animated_texture.py` it reads (`decode_gif_frames`,
//! `frames_allowed`, `cumulative`, `frame_at`).
//!
//! A Light or LightVolume with `colour_from_texture` is lit in Play by the
//! mean colour of the frame its picture is showing (of `colour_region` of it,
//! times `colour_gain`, tinted by its own colour or the sky cycle's). A
//! picture is measured once for the whole process. The colours are written
//! through the session's write log, which puts the authored ones back at Stop.
//! A light is looked at when its picture's next frame is due or its tint
//! changes; one lit by a still, once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use fio_json::{Map, Value};
use fio_logic::due::Due;
use fio_math::det;
use fio_world::fasthash::FastMap;
use fio_world::{Handle, ObjectRef, World};

use crate::assets::Assets;
use crate::writes::WriteLog;

pub const PROPERTY: &str = "colour_from_texture";
pub const REGION: &str = "colour_region";
pub const GAIN: &str = "colour_gain";
/// `MEASURE_SIDE`.
const MEASURE_SIDE: u32 = 96;
/// `MAX_GAIN`.
const MAX_GAIN: f64 = 64.0;

// `engine/animated_texture.py`'s limits and frame times.
const MAX_TEXTURE_PIXELS: u64 = 8192 * 8192;
const MAX_TEXTURE_DIMENSION: u32 = 16384;
const MAX_GIF_TOTAL_PIXELS: u64 = 64_000_000;
const MAX_GIF_FRAMES: usize = 512;
const MAX_GIF_DIMENSION: u32 = 4096;
const MIN_FRAME_SECONDS: f64 = 0.02;
const DEFAULT_FRAME_SECONDS: f64 = 0.1;

/// `(u0, v0, u1, v1)`: a part of a picture, v down from its top.
pub type Region = [f64; 4];

/// `FrameColours`: a picture's mean colour in each frame (display 0..255)
/// and each frame's end time in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameColours {
    pub colours: Vec<[f32; 3]>,
    pub ends: Vec<f64>,
}

impl FrameColours {
    pub fn index_at(&self, clock: f64) -> usize {
        frame_at(&self.ends, clock)
    }

    pub fn colour_at(&self, clock: f64) -> [f32; 3] {
        self.colours[self.index_at(clock).min(self.colours.len() - 1)]
    }
}

/// `animated_texture.frame_at(ends, clock)`.
pub fn frame_at(ends: &[f64], clock: f64) -> usize {
    match ends.last() {
        Some(&last) if ends.len() > 1 && clock > 0.0 && last > 0.0 => {
            let t = clock % last;
            ends.partition_point(|e| *e <= t).min(ends.len() - 1)
        }
        _ => 0,
    }
}

/// When [`frame_at`] may next give another frame than it does at `clock`; a
/// hair early, never late.
fn next_frame(ends: &[f64], clock: f64) -> f64 {
    match ends.last() {
        Some(&last) if ends.len() > 1 && last > 0.0 => {
            let left = ends[frame_at(ends, clock)] - clock.max(0.0) % last;
            clock + left - 1e-9 * (1.0 + clock.abs())
        }
        _ => f64::INFINITY,
    }
}

/// `region_of(value)`: None for the whole picture.
pub fn region_of(value: Option<&Value>) -> Option<Region> {
    let a = value?.as_array().filter(|a| a.len() >= 4)?;
    let mut r = [0.0; 4];
    for (out, v) in r.iter_mut().zip(a) {
        // Python's min and max let a NaN through as the bound.
        *out = number(v)?.max(0.0).min(1.0);
    }
    let [u0, v0, u1, v1] = r;
    let r = [u0.min(u1), v0.min(v1), u0.max(u1), v0.max(v1)];
    (r != [0.0, 0.0, 1.0, 1.0]).then(|| r.map(|v| fio_geometry::py::py_round(v, 4)))
}

/// `gain_of(value)`.
pub fn gain_of(value: Option<&Value>) -> f64 {
    match value.map_or(Some(1.0), number) {
        Some(g) if !g.is_nan() => g.clamp(0.0, MAX_GAIN),
        _ => 1.0,
    }
}

/// Python's `float(value)` of a stored value.
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Str(s) => s.trim().parse().ok(),
        v => v.as_f64(),
    }
}

/// A picture's frames, decoded: RGBA8 of one size, and their end times.
pub struct Frames {
    pub size: (u32, u32),
    pub rgba: Vec<Vec<u8>>,
    pub ends: Vec<f64>,
}

/// `decode_gif_frames` / `open_still_rgba`: every frame of an animated GIF
/// (its first alone when over the animation budget), a still as one.
pub fn decode(bytes: &[u8]) -> Option<Frames> {
    let fits = |w: u32, h: u32| {
        w > 0
            && h > 0
            && w.max(h) <= MAX_TEXTURE_DIMENSION
            && u64::from(w) * u64::from(h) <= MAX_TEXTURE_PIXELS
    };
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let gif = reader.format() == Some(image::ImageFormat::Gif);
    let (w, h) = reader.into_dimensions().ok()?;
    if !fits(w, h) {
        return None;
    }
    if !gif {
        let img = crate::pictures::load(bytes).ok()?.to_rgba8();
        return Some(Frames {
            size: img.dimensions(),
            rgba: vec![img.into_raw()],
            ends: vec![DEFAULT_FRAME_SECONDS],
        });
    }
    let (mut rgba, mut seconds): (Vec<Vec<u8>>, Vec<f64>) = (Vec::new(), Vec::new());
    let animates = w.max(h) <= MAX_GIF_DIMENSION;
    for frame in crate::pictures::gif_frames(bytes)? {
        let Ok(frame) = frame else { break };
        let (num, den) = frame.delay().numer_denom_ms();
        let s = f64::from(num) / f64::from(den.max(1)) / 1000.0;
        rgba.push(frame.into_buffer().into_raw());
        seconds.push(if s < 0.011 {
            DEFAULT_FRAME_SECONDS
        } else {
            s.max(MIN_FRAME_SECONDS)
        });
        let over = rgba.len() > MAX_GIF_FRAMES
            || rgba.len() as u64 * u64::from(w) * u64::from(h) > MAX_GIF_TOTAL_PIXELS;
        if !animates || over {
            rgba.truncate(1);
            seconds.truncate(1);
            break;
        }
    }
    let ends = seconds
        .iter()
        .scan(0.0, |t, s| {
            *t += s;
            Some(*t)
        })
        .collect();
    (!rgba.is_empty()).then_some(Frames {
        size: (w, h),
        rgba,
        ends,
    })
}

/// Display value (0..255) to linear light, as `np.power(x / 255, 2.2)`.
fn linear() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| det::powf(i as f32 / 255.0, 2.2)))
}

/// `mean_colour(image, region)` of an RGBA8 picture: the mean display colour
/// (0..255), averaged in linear light; transparent pixels count as black.
pub fn mean_colour(rgba: &[u8], (w, h): (u32, u32), region: Option<Region>) -> [f32; 3] {
    let (mut data, mut size) = (std::borrow::Cow::Borrowed(rgba), (w, h));
    if let Some([u0, v0, u1, v1]) = region {
        let span = |a: f64, b: f64, n: u32| {
            let lo = (a * f64::from(n)) as u32;
            let hi = ((b * f64::from(n)).round_ties_even() as u32).max(lo + 1);
            (lo, hi)
        };
        let ((x0, x1), (y0, y1)) = (span(u0, u1, w), span(v0, v1, h));
        // Past the edge Pillow's crop is transparent black.
        let mut out = vec![0u8; ((x1 - x0) * (y1 - y0) * 4) as usize];
        for y in y0..y1.min(h) {
            let from = ((y * w + x0) * 4) as usize;
            let n = ((x1.min(w) - x0.min(w)) * 4) as usize;
            let to = ((y - y0) * (x1 - x0) * 4) as usize;
            out[to..to + n].copy_from_slice(&rgba[from..from + n]);
        }
        (data, size) = (out.into(), (x1 - x0, y1 - y0));
    }
    let side = size.0.max(size.1);
    if side > MEASURE_SIDE {
        let k = f64::from(MEASURE_SIDE) / f64::from(side);
        let small = [size.0, size.1].map(|n| ((f64::from(n) * k) as u32).max(1));
        data = crate::pil_resize::bicubic_rgba(&data, size.0, size.1, small[0], small[1]).into();
    }
    let table = linear();
    let mut sum = [0.0f32; 3];
    for p in data.chunks_exact(4) {
        let a = f32::from(p[3]) / 255.0;
        for c in 0..3 {
            sum[c] += table[p[c] as usize] * a;
        }
    }
    let n = (data.len() / 4).max(1) as f32;
    sum.map(|s| det::powf((s / n).clamp(0.0, 1.0), 1.0 / 2.2) * 255.0)
}

/// `texture_path(name)`: under `assets/textures`, never out of it.
fn texture_path(name: &str) -> Option<String> {
    let name = name.trim().replace('\\', "/");
    if name.is_empty() || name.contains(':') || name.contains('\0') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for p in name.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| format!("assets/textures/{}", parts.join("/")))
}

type Key = (PathBuf, String, Option<[u64; 4]>);
type Measured = HashMap<Key, Option<Arc<FrameColours>>>;

fn cache() -> &'static Mutex<Measured> {
    static CACHE: OnceLock<Mutex<Measured>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn key_of(root: &Path, name: &str, region: Option<Region>) -> Key {
    (
        root.to_path_buf(),
        name.trim().to_string(),
        region.map(|r| r.map(f64::to_bits)),
    )
}

/// `frame_colours(name, region)` if it was measured already (the inner None:
/// it cannot be read).
pub fn measured(
    root: &Path,
    name: &str,
    region: Option<Region>,
) -> Option<Option<Arc<FrameColours>>> {
    cache()
        .lock()
        .unwrap()
        .get(&key_of(root, name, region))
        .cloned()
}

/// `frame_colours(name, region)` for each of `wants`, measured once for the
/// process; a picture several of them want parts of is decoded once.
pub fn measure(
    assets: &mut Assets,
    wants: &[(String, Option<Region>)],
) -> Vec<Option<Arc<FrameColours>>> {
    let root = assets.root().to_path_buf();
    let mut left: Vec<(String, Option<Region>)> = Vec::new();
    for w in wants {
        if measured(&root, &w.0, w.1).is_none() && !left.contains(w) {
            left.push(w.clone());
        }
    }
    while let Some((name, _)) = left.first().cloned() {
        let (same, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|w| w.0 == name);
        left = rest;
        let frames = texture_path(&name)
            .and_then(|p| assets.bytes(&p))
            .and_then(|b| decode(&b));
        for (_, region) in same {
            let found = frames.as_ref().map(|f| {
                let mut colours = vec![[0.0f32; 3]; f.rgba.len()];
                fio_par::for_each_mut(&mut colours, 2, |i, c| {
                    *c = mean_colour(&f.rgba[i], f.size, region)
                });
                Arc::new(FrameColours {
                    colours,
                    ends: f.ends.clone(),
                })
            });
            cache()
                .lock()
                .unwrap()
                .insert(key_of(&root, &name, region), found);
        }
    }
    wants
        .iter()
        .map(|(n, r)| measured(&root, n, *r).flatten())
        .collect()
}

/// The picture a Light or LightVolume follows.
fn followed(kind: &str, props: &Map) -> Option<(String, Option<Region>)> {
    if !matches!(kind, "light" | "lightvolume") {
        return None;
    }
    let name = props
        .get(PROPERTY)?
        .as_str()
        .filter(|n| !n.trim().is_empty())?;
    Some((name.to_string(), region_of(props.get(REGION))))
}

/// Measure the pictures the map's lights follow in the background, so that
/// Play finds them measured.
pub fn warm(root: PathBuf, world: &World) {
    let t = &world.things;
    let wants: Vec<_> = (0..t.len())
        .filter_map(|r| followed(&t.kind[r], &t.props[r]))
        .collect();
    if wants.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("fio-picture-warm".into())
        .spawn(move || {
            fio_par::background(|| {
                measure(&mut Assets::new(&root), &wants);
            })
        });
    if let Err(e) = spawned {
        eprintln!("[Light] pictures not measured ahead: {e}");
    }
}

/// `tinted(frame_colour, tint, gain)`.
pub fn tinted(frame: [f32; 3], tint: [f64; 3], gain: f64) -> [f64; 3] {
    let mut rgb: [f64; 3] = std::array::from_fn(|c| f64::from(frame[c]) * gain * tint[c] / 255.0);
    let top = rgb[0].max(rgb[1]).max(rgb[2]);
    if top > 255.0 {
        rgb = rgb.map(|c| c * 255.0 / top);
    }
    rgb.map(|c| fio_geometry::py::py_round(c.max(0.0), 1))
}

/// `_display_colour(value)`.
fn display_colour(value: Option<&Value>) -> Option<[f64; 3]> {
    let a = value?.as_array().filter(|a| a.len() >= 3)?;
    let mut out = [0.0; 3];
    for (o, v) in out.iter_mut().zip(a) {
        *o = number(v).filter(|v| !v.is_nan())?.clamp(0.0, 255.0);
    }
    Some(out)
}

fn list(c: [f64; 3]) -> Value {
    Value::Array(c.iter().map(|v| Value::Float(*v)).collect())
}

struct Follower {
    thing: Handle,
    frames: Arc<FrameColours>,
    gain: f64,
    authored: [f64; 3],
    /// The `colour` exactly as authored (`None`: there was none).
    original: Option<Value>,
    tint: [f64; 3],
    written: Option<[f64; 3]>,
}

/// `TextureLights`: the animation clock -- unpaused Play time -- and the
/// lights that follow a picture.
#[derive(Default)]
pub struct TextureLights {
    pub clock: f64,
    lights: Vec<Follower>,
    /// When each light's picture shows its next frame.
    due: Due,
    of: FastMap<Handle, u32>,
    /// The lights with a new tint.
    tinted: Vec<u64>,
    /// Scratch.
    now: Vec<u64>,
    /// How many lights have been looked at.
    pub looked: u64,
}

impl TextureLights {
    /// `start(things)`: nothing is written until the first [`Self::update`],
    /// so the sky cycle still reads the authored colours.
    pub fn start(world: &World, root: &Path) -> TextureLights {
        let t = &world.things;
        let rows: Vec<(usize, (String, Option<Region>))> = (0..t.len())
            .filter_map(|r| Some((r, followed(&t.kind[r], &t.props[r])?)))
            .collect();
        if rows.is_empty() {
            return TextureLights::default();
        }
        let wants: Vec<_> = rows.iter().map(|r| r.1.clone()).collect();
        let found = measure(&mut Assets::new(root), &wants);
        let lights = rows
            .iter()
            .zip(found)
            .filter_map(|((r, _), frames)| {
                let props = &t.props[*r];
                let authored = display_colour(props.get("colour")).unwrap_or([255.0; 3]);
                Some(Follower {
                    thing: t.handle(*r),
                    frames: frames?,
                    gain: gain_of(props.get(GAIN)),
                    authored,
                    original: props.get("colour").cloned(),
                    tint: authored,
                    written: None,
                })
            })
            .collect();
        let mut out = TextureLights {
            lights,
            ..Default::default()
        };
        out.of = out
            .lights
            .iter()
            .zip(0..)
            .map(|(f, i)| (f.thing, i))
            .collect();
        out.look_at_all();
        out
    }

    fn look_at_all(&mut self) {
        self.due.clear();
        (0..self.lights.len() as u64).for_each(|i| self.due.push(f64::NEG_INFINITY, i));
    }

    /// The things that follow a picture (`follows`): the sky cycle tints
    /// them instead of writing their colour.
    pub fn things(&self) -> impl Iterator<Item = Handle> + '_ {
        self.lights.iter().map(|f| f.thing)
    }

    /// `set_tint(thing, colour)`.
    pub fn set_tint(&mut self, thing: Handle, colour: [f64; 3]) {
        if let Some(&i) = self.of.get(&thing) {
            self.lights[i as usize].tint = colour.map(|c| c.clamp(0.0, 255.0));
            self.tinted.push(i.into());
        }
    }

    /// `update(delta)`: one unpaused Play tick.
    pub fn update(&mut self, world: &mut World, writes: &mut WriteLog, delta: f64) {
        self.clock += delta.max(0.0);
        self.refresh(world, writes);
    }

    /// `refresh()`: write the colours that changed.
    pub fn refresh(&mut self, world: &mut World, writes: &mut WriteLog) {
        let mut now = std::mem::take(&mut self.now);
        if self.due.take(self.clock, &mut now) {
            for &i in &now {
                let ends = &self.lights[i as usize].frames.ends;
                self.due.push(next_frame(ends, self.clock), i);
            }
        }
        if !self.tinted.is_empty() {
            now.append(&mut self.tinted);
            now.sort_unstable();
            now.dedup();
        }
        self.looked += now.len() as u64;
        for &i in &now {
            let f = &mut self.lights[i as usize];
            let colour = tinted(f.frames.colour_at(self.clock), f.tint, f.gain);
            if f.written == Some(colour) {
                continue;
            }
            f.written = Some(colour);
            writes.write_keys(world, ObjectRef::Thing(f.thing), &["colour"], true, |m| {
                m.insert("colour", list(colour));
            });
        }
        self.now = now;
        if cfg!(debug_assertions) {
            for f in &self.lights {
                let colour = tinted(f.frames.colour_at(self.clock), f.tint, f.gain);
                assert_eq!(
                    f.written,
                    Some(colour),
                    "a frame came and its light was not looked at"
                );
            }
        }
    }

    /// `snapshot()`: the clock and the lights' own colours, by id.
    pub fn snapshot(&self, world: &World) -> Value {
        let mut lights = Map::new();
        for f in &self.lights {
            let Some(r) = world.things.row(f.thing) else {
                continue;
            };
            let id = crate::savegame::id_of(&world.things.props[r]);
            if id.is_empty() {
                continue;
            }
            let own = f
                .original
                .clone()
                .filter(|v| display_colour(Some(v)).is_some());
            let mut entry = Map::new();
            entry.insert("authored", own.unwrap_or_else(|| list(f.authored)));
            entry.insert("tint", list(f.tint));
            lights.insert(id, Value::Object(entry));
        }
        let mut out = Map::new();
        out.insert("clock", Value::Float(self.clock));
        out.insert("lights", Value::Object(lights));
        Value::Object(out)
    }

    /// `restore(saved)`: carry on from [`Self::snapshot`].
    pub fn restore(&mut self, world: &mut World, writes: &mut WriteLog, saved: Option<&Value>) {
        let Some(saved) = saved.and_then(Value::as_object) else {
            return;
        };
        if let Some(c) = saved
            .get("clock")
            .and_then(number)
            .filter(|c| c.abs() <= crate::savegame::LARGEST)
        {
            self.clock = c.max(0.0);
        }
        if let Some(bases) = saved.get("lights").and_then(Value::as_object) {
            for f in &mut self.lights {
                let Some(r) = world.things.row(f.thing) else {
                    continue;
                };
                let id = crate::savegame::id_of(&world.things.props[r]);
                let Some(entry) = bases.get(&id).and_then(Value::as_object) else {
                    continue;
                };
                if let Some(own) = display_colour(entry.get("authored")) {
                    f.authored = own;
                    f.original = entry.get("authored").cloned();
                }
                f.tint = display_colour(entry.get("tint")).unwrap_or(f.authored);
            }
        }
        for f in &mut self.lights {
            f.written = None;
        }
        self.look_at_all();
        self.refresh(world, writes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_never_missed_between_two_looks() {
        // However the clock comes to run (ticks added up, a restored save),
        // the frame is another only at or after the time it was said to be.
        for ends in [
            vec![0.1],
            vec![0.1, 0.2, 0.3],
            vec![0.02, 0.07, 1.3, 1.3000001],
            vec![0.0, 0.0],
        ] {
            for from in [0.0, 0.013, 1234.5, 1.0e6] {
                let mut clock: f64 = from;
                let (mut shown, mut due) = (frame_at(&ends, clock), next_frame(&ends, clock));
                let mut looks = 0;
                for _ in 0..20_000 {
                    clock += 1.0 / 60.0;
                    if due <= clock {
                        looks += 1;
                        (shown, due) = (frame_at(&ends, clock), next_frame(&ends, clock));
                    }
                    assert_eq!(shown, frame_at(&ends, clock), "{ends:?} at {clock}");
                }
                assert!(ends.len() > 2 || looks == 0);
            }
        }
    }
}
