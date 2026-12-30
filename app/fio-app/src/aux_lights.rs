//! Lights that are no entity's: the emissive Glow and Water brushes (neon,
//! glowing water) and the emissive screens (GUIs, GIF faces, a model's
//! screens), which light what is in front of them in the colour they show.
//!
//! Python reference: `engine/render_table.py` (`brush_lights`,
//! `_emissive_light`), `engine/screen_light.py` and
//! `EntityTable.set_aux_lights`. They cast no shadows.
//!
//! Change-driven: the brushes come from the world's journal, the screens
//! from [`GuiScreens`], and a screen's colour is measured (in the
//! background) once for each look. [`AuxLights::version`] moves only when a
//! row changed. Screens near one another that face the same way and show
//! nearly the same colour share one light, as Python's do.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};

use fio_geometry::brush::GeoCache;
use fio_geometry::{faces, placement};
use fio_json::{Map, Value};
use fio_physics::inputs::{Following, Moved};
use fio_sim::gui::{ElementView, FaceFrame};
use fio_sim::texture_light::{self, FrameColours, Region};
use fio_world::change_log::ChangeLog;
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::{Handle, World};

use crate::gui_bake::Baker;
use crate::scene::LightRow;

type V3 = [f64; 3];

const STANDOFF: f64 = 2.0;
const RADIUS_PER_UNIT: f64 = 8.0;
const RADIUS: (f64, f64) = (64.0, 640.0);
const GAIN: f64 = 4.0;
const BASE_INTENSITY: f64 = 1.0;
const BOX_SIDE: f64 = 0.45;
const BOX_BELOW: f64 = 0.75;
const BOX_ABOVE: f64 = 0.35;
const BOX_NEAR: f64 = 0.5;
const BATCH_SPAN: f64 = 2.75;
const BATCH_RISE: f64 = 0.5;
const HUE_BINS: i64 = 12;
const BRIGHTNESS_STEP: f64 = 1.6;
const GREY_SATURATION: f64 = 0.12;
pub(crate) const FALLOFF_ROUND: f32 = 1.0;
/// The first of the ids of the screens' lights, past every brush slot.
pub const SCREEN: u32 = 1 << 31;
/// ... and of the festoon lights' (`cables::light`), up to eight a cable.
const CABLE: u32 = 1 << 30;
/// Looks remembered (`CACHE_LIMIT`).
const CACHE_LIMIT: usize = 1024;

/// `_number(value, default)`.
fn number(v: Option<&Value>, default: f64) -> f64 {
    let n = match v {
        Some(Value::Str(s)) => s.trim().parse().ok(),
        Some(v) => v.as_f64(),
        None => None,
    };
    n.filter(|n: &f64| n.is_finite()).unwrap_or(default)
}

/// `_truthy(value, default)`.
fn truthy(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Str(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
    }
}

/// An emissive screen's `(intensity, reach)` settings, from its brush or
/// Prop: a reach of 0 is worked out from the screen's size.
pub fn screen_settings(rec: &Map) -> (f64, f64) {
    let n = |k, d| number(rec.get(k), d).max(0.0);
    (n("emissive_intensity", 1.0), n("emissive_radius", 0.0))
}

/// Whether a Prop's screen lights: its own `emissive`, else its material's.
pub fn prop_emits(props: &Map, material: bool) -> bool {
    truthy(props.get("emissive"), material)
}

/// Which light an emissive brush is: `Some(water)` for Water and a Glow that
/// is on (one light for the whole brush), `None` for the rest (its screens
/// light, if it has any).
fn glows(rec: &Map) -> Option<bool> {
    let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
    let shader = rec.get("shader").and_then(Value::as_str);
    if on("is_gravity_volume") || on("is_section") {
        None
    } else if fio_geometry::kinds::is_water_brush(rec) {
        Some(true)
    } else if on("is_fog") || shader != Some("Glow") || on("glow_off") {
        None
    } else {
        Some(false)
    }
}

/// Whether the screens on a brush light: emissive, and no light itself.
pub fn brush_screens_emit(rec: &Map) -> bool {
    truthy(rec.get("emissive"), false) && glows(rec).is_none()
}

/// `auto_radius(area)`.
pub fn auto_radius(area: f64) -> f64 {
    (RADIUS_PER_UNIT * area.max(0.0).sqrt()).clamp(RADIUS.0, RADIUS.1)
}

/// How large a GUI is drawn to be measured. Python's 48 (`MEASURE_SIDE`)
/// is too few pixels for this baker's text, which comes out a third too
/// bright; from here on it measures as Python's does.
const MEASURE_SIDE: f32 = 512.0;

/// `light_colour(mean)`: a screen's mean display colour (0..255) as its
/// light's colour (0..1).
pub fn light_colour(mean: V3) -> V3 {
    let c = mean.map(|v| v * (GAIN / 255.0));
    let top = c[0].max(c[1]).max(c[2]);
    c.map(|v| if top > 1.0 { v / top } else { v }.clamp(0.0, 1.0))
}

/// `colour_class(mean)`'s bins: screens in different ones never share a
/// light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourClass {
    Dark,
    Grey(i64),
    Hue(i64, i64),
}

pub fn colour_class(mean: V3) -> ColourClass {
    let [r, g, b] = mean.map(|v| v / 255.0);
    let (top, low) = (r.max(g).max(b), r.min(g).min(b));
    if top <= 1e-4 {
        return ColourClass::Dark;
    }
    let brightness = (top.ln() / BRIGHTNESS_STEP.ln()).floor() as i64;
    if (top - low) / top < GREY_SATURATION {
        return ColourClass::Grey(brightness);
    }
    let hue = if top == r {
        ((g - b) / (top - low)).rem_euclid(6.0)
    } else if top == g {
        (b - r) / (top - low) + 2.0
    } else {
        (r - g) / (top - low) + 4.0
    };
    let bin = (hue / 6.0 * HUE_BINS as f64).round_ties_even() as i64;
    ColourClass::Hue(bin.rem_euclid(HUE_BINS), brightness)
}

/// `_normal_bin(normal)`: 8 headings, or 8 for up and 9 for down.
fn normal_bin(n: V3) -> i64 {
    if n[1] > 0.7 {
        return 8;
    }
    if n[1] < -0.7 {
        return 9;
    }
    let turn = n[0].atan2(n[2]) / (std::f64::consts::PI / 4.0);
    (turn.round_ties_even() as i64).rem_euclid(8)
}

/// What a screen's light takes its colour from.
#[derive(Clone, Debug)]
pub enum Shows {
    /// One look, of this mean display colour.
    Still(V3),
    /// A GIF, frame by frame: its name, and its colours.
    Film(String, Arc<FrameColours>),
}

/// One emissive screen (`Screen`).
#[derive(Clone, Debug)]
pub struct Screen {
    pub centre: V3,
    pub normal: V3,
    pub right: V3,
    pub up: V3,
    pub width: f64,
    pub height: f64,
    pub intensity: f64,
    pub radius: f64,
    pub shows: Shows,
}

impl Screen {
    /// `_place(screen)`; None for a face with no size.
    pub fn new(f: &FaceFrame, (intensity, radius): (f64, f64), shows: Shows) -> Option<Screen> {
        if f.width <= 1e-6 || f.height <= 1e-6 {
            return None;
        }
        let area = f.width * f.height;
        Some(Screen {
            centre: f.centre(),
            normal: f.normal,
            right: f.right.map(|v| v / f.width),
            up: f.down.map(|v| -v / f.height),
            width: f.width,
            height: f.height,
            intensity,
            radius: if radius > 0.0 {
                radius
            } else {
                auto_radius(area)
            },
            shows,
        })
    }

    fn area(&self) -> f64 {
        self.width * self.height
    }

    fn mean(&self, clock: f64) -> V3 {
        match &self.shows {
            Shows::Still(c) => *c,
            Shows::Film(_, f) => f.colour_at(clock).map(f64::from),
        }
    }

    /// `_member_box(s)`: the low and high corners of the box it lights.
    fn lit_box(&self) -> (V3, V3) {
        let r = self.radius;
        let side = self.width / 2.0 + BOX_SIDE * r;
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for a in [-side, side] {
            for b in [-BOX_BELOW * r, BOX_ABOVE * r] {
                for c in [BOX_NEAR, r] {
                    for k in 0..3 {
                        let v = self.centre[k]
                            + self.right[k] * a
                            + self.up[k] * b
                            + self.normal[k] * c;
                        lo[k] = lo[k].min(v);
                        hi[k] = hi[k].max(v);
                    }
                }
            }
        }
        (lo, hi)
    }
}

/// `group(screens)`: the screens that share a light, as indices.
pub fn group(screens: &[Screen]) -> Vec<Vec<usize>> {
    #[derive(PartialEq)]
    enum Look<'a> {
        Film(&'a str),
        Still(ColourClass),
    }
    let mut classes: Vec<((Look<'_>, i64), Vec<usize>)> = Vec::new();
    for (i, s) in screens.iter().enumerate() {
        let look = match &s.shows {
            Shows::Film(name, _) => Look::Film(name),
            Shows::Still(c) => Look::Still(colour_class(*c)),
        };
        let key = (look, normal_bin(s.normal));
        match classes.iter_mut().find(|c| c.0 == key) {
            Some(c) => c.1.push(i),
            None => classes.push((key, vec![i])),
        }
    }
    let mut out = Vec::new();
    for (_, mut members) in classes {
        let place = |i: usize| {
            let c = screens[i].centre;
            [fio_geometry::py::py_round(c[1], 1), c[0], c[2]]
        };
        members.sort_by(|a, b| {
            place(*a)
                .partial_cmp(&place(*b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        struct Open {
            lo: V3,
            hi: V3,
            span: f64,
            rise: f64,
            members: Vec<usize>,
        }
        let mut open: Vec<Open> = Vec::new();
        for i in members {
            let p = screens[i].centre;
            let (span, rise) = (
                BATCH_SPAN * screens[i].radius,
                BATCH_RISE * screens[i].radius,
            );
            let fits = open.iter_mut().find_map(|g| {
                let lo: V3 = std::array::from_fn(|k| g.lo[k].min(p[k]));
                let hi: V3 = std::array::from_fn(|k| g.hi[k].max(p[k]));
                let limit = span.min(g.span);
                (hi[0] - lo[0] <= limit
                    && hi[2] - lo[2] <= limit
                    && hi[1] - lo[1] <= rise.min(g.rise))
                .then_some((g, lo, hi))
            });
            match fits {
                Some((g, lo, hi)) => {
                    (g.lo, g.hi) = (lo, hi);
                    g.members.push(i);
                }
                None => open.push(Open {
                    lo: p,
                    hi: p,
                    span,
                    rise,
                    members: vec![i],
                }),
            }
        }
        out.extend(open.into_iter().map(|g| g.members));
    }
    out
}

/// `shape(g)` and `_publish`: the light row of the screens `members` at the
/// animation clock, and its source's size.
pub fn shape(screens: &[Screen], members: &[usize], clock: f64) -> (LightRow, f32) {
    let of = || members.iter().map(|&i| &screens[i]);
    let weight = |s: &Screen| (s.area() * s.intensity).max(1e-9);
    let total: f64 = of().map(weight).sum();
    let area: f64 = of().map(|s| s.area().max(1e-9)).sum();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let (mut source, mut colour) = ([0.0; 3], [0.0; 3]);
    for s in of() {
        let (a, b) = s.lit_box();
        // A film's colours are weighed by area alone.
        let share = match s.shows {
            Shows::Still(_) => weight(s) / total,
            Shows::Film(..) => s.area() / area,
        };
        let mean = s.mean(clock);
        for k in 0..3 {
            lo[k] = lo[k].min(a[k]);
            hi[k] = hi[k].max(b[k]);
            source[k] += (s.centre[k] + s.normal[k] * STANDOFF) * weight(s) / total;
            colour[k] += mean[k] * share;
        }
    }
    let centre: V3 = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let half: V3 = std::array::from_fn(|k| (hi[k] - lo[k]) / 2.0);
    let far: f64 = (0..3)
        .map(|k| (half[k] + (source[k] - centre[k]).abs()).powi(2))
        .sum();
    let size = of().map(|s| s.width.min(s.height)).sum::<f64>() / members.len() as f64 / 2.0;
    let (s, c, m, h) = (
        source.map(|v| v as f32),
        light_colour(colour).map(|v| v as f32),
        centre.map(|v| v as f32),
        half.map(|v| v as f32),
    );
    let row = [
        s[0],
        s[1],
        s[2],
        (BASE_INTENSITY * total / area) as f32,
        c[0],
        c[1],
        c[2],
        (far.sqrt() + 1.0) as f32,
        m[0],
        m[1],
        m[2],
        0.0,
        h[0],
        h[1],
        h[2],
        FALLOFF_ROUND,
    ];
    (row, size as f32)
}

/// The light of a brush that is not hidden: its row and its source's size.
fn brush_light(
    rec: &Map,
    solver: &GeoCache,
    runtime: Option<&placement::Runtime>,
) -> Option<(LightRow, f32)> {
    if !rec.get("emissive").is_some_and(Value::truthy) {
        return None;
    }
    let water = glows(rec)?;
    let amount = |k: &str, default: f64| match rec.get(k) {
        None => Some(default),
        Some(v) => Some(number(Some(v), f64::NAN)).filter(|v| *v > 0.0),
    };
    let (intensity, radius) = (
        amount("emissive_intensity", 1.0)?,
        amount("emissive_radius", 256.0)?,
    );
    let b = placement::world_box(rec, solver, runtime);
    let (tint, default) = if water {
        (rec.get("water_tint"), [0.0, 0.4, 0.6])
    } else {
        (
            rec.get("tint").filter(|v| v.truthy()).or(rec.get("colour")),
            [1.0; 3],
        )
    };
    // `normalize_color`: a component over 1 is of 255.
    let colour = match tint.and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => std::array::from_fn(|k| {
            let c = number(Some(&a[k]), 0.0);
            if c > 1.0 {
                c / 255.0
            } else {
                c
            }
        }),
        Some(_) | None => default,
    };
    let c = colour.map(|v: f64| v.clamp(0.0, 1.0) as f32);
    let mut row = [0.0; 16];
    // Water glows from its surface, not from the middle of its depth.
    let at = [b[0], b[1] + if water { b[4] } else { 0.0 }, b[2]];
    row[..3].copy_from_slice(&at.map(|v| v as f32));
    row[3] = intensity as f32;
    row[4..7].copy_from_slice(&c);
    row[7] = radius as f32;
    Some((row, b[3].max(b[4]).max(b[5]) as f32))
}

/// `_face_region(material)`: the part of its picture a brush face shows.
fn face_region(m: &faces::Material) -> Option<Region> {
    let (su, sv) = m.uv_scale.filter(|_| !m.natural)?;
    let along = |s: f64, t: f64| {
        let s = s.abs();
        let a = t - t.floor();
        if s >= 1.0 || a + s > 1.0 + 1e-6 {
            (0.0, 1.0)
        } else {
            (a, a + s)
        }
    };
    let ((u0, u1), (v0, v1)) = (along(su, m.uv_shift.0), along(sv, m.uv_shift.1));
    Some([u0, v0, u1, v1])
}

/// A GUI that lights, as [`GuiScreens`](crate::gui_screens::GuiScreens)
/// shows it now.
#[derive(Clone, Debug)]
pub struct GuiEmitter {
    pub frame: FaceFrame,
    pub settings: (f64, f64),
    pub layout: Arc<Map>,
    pub views: Arc<Vec<ElementView>>,
}

/// A GIF on a face of an emissive brush.
struct FilmFace {
    frame: FaceFrame,
    settings: (f64, f64),
    name: String,
    region: Option<Region>,
}

/// `_without_words(layout)`: how a GUI looks, not what it says.
fn without_words(v: &Value) -> Value {
    const WORDS: [&str; 7] = [
        "text", "items", "params", "name", "selected", "typed", "message",
    ];
    match v {
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, v) in m.iter().filter(|(k, _)| !WORDS.contains(&&***k)) {
                out.insert(k.to_string(), without_words(v));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(without_words).collect()),
        v => v.clone(),
    }
}

/// `_look_key`: equal for GUIs that look alike.
fn look_key(layout: &Map, views: &[ElementView]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    fio_json::dumps_compact(&without_words(&Value::Object(layout.clone()))).hash(&mut h);
    if !fio_sim::gui::layout_bindings(layout).is_empty() {
        views.hash(&mut h);
    }
    h.finish()
}

/// What is measured in the background.
enum Job {
    Gui(u64, Arc<Map>, Arc<Vec<ElementView>>),
    Film(String, Option<Region>),
}

enum Found {
    Gui(u64, V3),
    Film((String, Option<[u64; 4]>), Option<Arc<FrameColours>>),
}

fn film_key(name: &str, region: Option<Region>) -> (String, Option<[u64; 4]>) {
    (name.to_string(), region.map(|r| r.map(f64::to_bits)))
}

fn measure(baker: &mut Baker, assets: &mut fio_sim::assets::Assets, job: Job) -> Found {
    match job {
        Job::Gui(key, layout, views) => {
            let p = baker.bake_within(&layout, &views, MEASURE_SIDE);
            Found::Gui(
                key,
                texture_light::mean_colour(&p.px, (p.w, p.h), None).map(f64::from),
            )
        }
        Job::Film(name, region) => {
            let found = texture_light::measure(assets, &[(name.clone(), region)])
                .pop()
                .flatten();
            Found::Film(film_key(&name, region), found)
        }
    }
}

type Worker = (mpsc::Sender<Job>, mpsc::Receiver<Found>);

/// The lights (see the module doc).
pub struct AuxLights {
    root: PathBuf,
    cursor: Option<Cursor>,
    moved: Following,
    solver: GeoCache,
    /// The emissive brushes' lights, by row, and their film faces.
    glows: BTreeMap<u32, (LightRow, f32)>,
    films: BTreeMap<u32, Vec<FilmFace>>,
    /// The festoon lights', by their id, and whether they are others now.
    strung: BTreeMap<u32, (LightRow, f32)>,
    restrung: bool,
    /// Those of them Play may move, each with where it was last found.
    movable: BTreeMap<u32, (Handle, Option<placement::Runtime>)>,
    /// By slot: brushes live for the others of a match alone, which give no
    /// light here, and those that went in or out since the last look
    /// ([`crate::scene::Scene::sync_bubble`]).
    pub elsewhere: fio_world::fasthash::FastSet<u32>,
    pub flipped: Vec<u32>,
    film_colours: HashMap<(String, Option<[u64; 4]>), Option<Arc<FrameColours>>>,
    /// Each GUI emitter's look, by its layout and views, and its colour: the
    /// last one known until a new look is measured.
    looks: Vec<(Arc<Map>, Arc<Vec<ElementView>>, u64, Option<V3>)>,
    colours: HashMap<u64, V3>,
    asked: HashSet<u64>,
    films_asked: HashSet<(String, Option<[u64; 4]>)>,
    worker: Option<Worker>,
    emitters_seen: u64,
    screens: Vec<Screen>,
    groups: Vec<Vec<usize>>,
    /// The groups with a film in them, whose light goes by the clock, and the
    /// clock they were last lit at.
    playing: Vec<usize>,
    clock: f64,
    /// Sources looked at by the last sync (tests: 0 on an idle frame).
    pub looked: usize,
    /// The lights: brushes' first, then the screens', and each source's size.
    pub rows: Vec<LightRow>,
    pub sizes: Vec<f32>,
    /// What each is of: a brush's slot, or a screen's group ([`SCREEN`]).
    pub ids: Vec<u32>,
    /// How many of them are brushes' and cables'.
    pub brushes: usize,
    /// Moves when `rows` or `sizes` changed; and which rows did.
    pub version: u64,
    pub changes: ChangeLog<u32>,
    /// Moves when their number or reach changed.
    pub lamps_version: u64,
}

impl Default for AuxLights {
    fn default() -> Self {
        Self::new()
    }
}

impl AuxLights {
    pub fn new() -> AuxLights {
        AuxLights {
            root: PathBuf::new(),
            cursor: None,
            moved: Following::default(),
            solver: GeoCache::default(),
            glows: BTreeMap::new(),
            films: BTreeMap::new(),
            strung: BTreeMap::new(),
            restrung: false,
            movable: BTreeMap::new(),
            elsewhere: Default::default(),
            flipped: Vec::new(),
            film_colours: HashMap::new(),
            looks: Vec::new(),
            colours: HashMap::new(),
            asked: HashSet::new(),
            films_asked: HashSet::new(),
            worker: None,
            emitters_seen: 0,
            screens: Vec::new(),
            groups: Vec::new(),
            playing: Vec::new(),
            clock: 0.0,
            looked: 0,
            rows: Vec::new(),
            sizes: Vec::new(),
            ids: Vec::new(),
            brushes: 0,
            version: 0,
            changes: ChangeLog::default(),
            lamps_version: 0,
        }
    }

    /// Take the changes of the brushes: those whose light may have changed,
    /// and whether a film face did.
    fn follow(
        &mut self,
        world: &mut World,
        runtime: Option<&dyn fio_physics::MoverRuntime>,
    ) -> (Vec<u32>, bool) {
        let slots: Option<Vec<u32>> = match self.cursor {
            None => {
                self.cursor = Some(world.subscribe_brushes(ALL));
                None
            }
            Some(c) => match world.drain_brushes(c) {
                Drained::Overflow => None,
                Drained::Rows(rows) => Some(rows.into_iter().map(|(s, _)| s).collect()),
            },
        };
        let mut slots = match slots {
            Some(s) => s,
            None => {
                self.glows.clear();
                self.films.clear();
                self.movable.clear();
                (0..world.brushes.len())
                    .map(|r| world.brushes.handle(r).slot)
                    .collect()
            }
        };
        // Of those Play may move, the ones that did.
        let elsewhere = |slot: &u32| {
            let (h, at) = self.movable.get(slot)?;
            let there = runtime.filter(|_| world.brushes.row(*h).is_some());
            (there.and_then(|r| r.runtime(*h)) != *at).then_some(*slot)
        };
        match self.moved.look(runtime) {
            Moved::These(moved) => {
                slots.extend(moved.iter().filter_map(|h| elsewhere(&h.slot)));
            }
            Moved::Any => {
                self.looked += self.movable.len();
                fio_prof::tally::rows(self.movable.len());
                slots.extend(self.movable.keys().filter_map(elsewhere));
            }
        }
        slots.append(&mut self.flipped);
        slots.sort_unstable();
        slots.dedup();
        self.looked += slots.len();
        fio_prof::tally::rows(slots.len());
        let (mut lit, mut changed) = (Vec::new(), false);
        for slot in slots {
            let had = self.films.remove(&slot).is_some();
            if self.glows.remove(&slot).is_some() {
                lit.push(slot);
            }
            self.movable.remove(&slot);
            changed |= had;
            let Some(row) = world.brushes.slot_row(slot) else {
                continue;
            };
            let h = world.brushes.handle(row);
            let Some(rec) = world.brushes.record(h) else {
                continue;
            };
            let hidden = world.brushes.hidden(row) || self.elsewhere.contains(&slot);
            if hidden || !rec.get("emissive").is_some_and(Value::truthy) {
                continue;
            }
            let now = runtime.and_then(|r| r.runtime(h));
            if placement::is_dynamic(rec) {
                self.movable.insert(slot, (h, now));
            }
            if let Some(l) = brush_light(rec, &self.solver, now.as_ref()) {
                self.glows.insert(slot, l);
                lit.push(slot);
            }
            if !brush_screens_emit(rec) {
                continue;
            }
            let mut out = Vec::new();
            for key in faces::face_keys(rec) {
                let m = faces::face_material(rec, &key);
                if !m.texture.to_lowercase().ends_with(".gif")
                    || fio_sim::gui::layout_for(rec, &key).is_some()
                {
                    continue;
                }
                let frame =
                    fio_sim::gui::brush_face_frame(rec, &key, None, &self.solver, now.as_ref());
                if let Some(frame) = frame {
                    let region = face_region(&m);
                    out.push(FilmFace {
                        frame,
                        settings: screen_settings(rec),
                        name: m.texture,
                        region,
                    });
                }
            }
            if !out.is_empty() {
                changed = true;
                self.films.insert(slot, out);
            }
        }
        (lit, changed)
    }

    /// Measure in the background; at once in a scripted run, so that a
    /// capture is the same picture every time.
    fn ask(&mut self, job: Job) {
        if crate::clock::scripted() {
            let mut assets = fio_sim::assets::Assets::new(&self.root);
            let found = measure(&mut Baker::new(&self.root), &mut assets, job);
            self.take(found);
            return;
        }
        if self.worker.is_none() {
            let (tx, jobs) = mpsc::channel::<Job>();
            let (done, rx) = mpsc::channel();
            let root = self.root.clone();
            let spawned = std::thread::Builder::new()
                .name("fio-screen-light".into())
                .spawn(move || {
                    let (mut baker, mut assets) =
                        (Baker::new(&root), fio_sim::assets::Assets::new(&root));
                    // (Each by itself: a job that waited for the next would
                    // keep one of the pool's few threads for good, and with
                    // it whatever that thread was in the middle of.)
                    for job in jobs {
                        let found = fio_par::background(|| measure(&mut baker, &mut assets, job));
                        if done.send(found).is_err() {
                            break;
                        }
                    }
                });
            if let Err(e) = spawned {
                eprintln!("[Screen light] {e}");
                return;
            }
            self.worker = Some((tx, rx));
        }
        if let Some((tx, _)) = &self.worker {
            let _ = tx.send(job);
        }
    }

    fn take(&mut self, found: Found) {
        match found {
            Found::Gui(key, colour) => {
                self.asked.remove(&key);
                self.colours.insert(key, colour);
            }
            Found::Film(key, colours) => {
                self.film_colours.insert(key, colours);
            }
        }
    }

    /// The lights of the cable from the path node in `slot` are these now.
    pub fn string(&mut self, slot: u32, lights: Vec<(LightRow, f32)>) {
        let first = CABLE | slot << 3;
        let had: Vec<_> = self
            .strung
            .range(first..first + 8)
            .map(|(_, l)| *l)
            .collect();
        if had == lights {
            return;
        }
        for id in first..first + 8 {
            self.strung.remove(&id);
        }
        self.strung.extend((first..first + 8).zip(lights));
        self.restrung = true;
    }

    /// No cable gives light any more.
    pub fn unstring(&mut self) {
        self.restrung |= !self.strung.is_empty();
        self.strung.clear();
    }

    /// Whether colours are still being measured (the view is drawn again
    /// when they come).
    pub fn measuring(&self) -> bool {
        !self.asked.is_empty() || self.films_asked.len() > self.film_colours.len()
    }

    /// Bring the lights up to date: `emitters` as [`GuiScreens`] shows them
    /// (`seen` moves when they changed), GIFs at the animation `clock`.
    ///
    /// [`GuiScreens`]: crate::gui_screens::GuiScreens
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        root: &std::path::Path,
        world: &mut World,
        runtime: Option<&dyn fio_physics::MoverRuntime>,
        emitters: &[GuiEmitter],
        seen: u64,
        clock: f64,
    ) {
        let _stage = fio_prof::tally::within("aux lights");
        if self.root != root {
            self.root = root.to_path_buf();
            self.worker = None;
        }
        self.looked = 0;
        let (lit, mut again) = self.follow(world, runtime);
        while let Some(found) = self.worker.as_ref().and_then(|w| w.1.try_recv().ok()) {
            self.take(found);
            again = true;
        }
        if self.emitters_seen != seen {
            self.emitters_seen = seen;
            again = true;
            if self.colours.len() > CACHE_LIMIT {
                self.colours.clear();
            }
            let held = std::mem::take(&mut self.looks);
            for (i, e) in emitters.iter().enumerate() {
                let same = held
                    .get(i)
                    .filter(|h| Arc::ptr_eq(&h.0, &e.layout) && Arc::ptr_eq(&h.1, &e.views));
                let key = same.map_or_else(|| look_key(&e.layout, &e.views), |h| h.2);
                let last = held
                    .get(i)
                    .filter(|_| held.len() == emitters.len())
                    .and_then(|h| h.3);
                self.looks
                    .push((e.layout.clone(), e.views.clone(), key, last));
                if !self.colours.contains_key(&key) && self.asked.insert(key) {
                    self.ask(Job::Gui(key, e.layout.clone(), e.views.clone()));
                }
            }
        }
        if again {
            fio_prof::tally::rows(self.films.len() + self.looks.len());
            let wants: Vec<_> = self
                .films
                .values()
                .flatten()
                .map(|f| (f.name.clone(), f.region))
                .collect();
            for (name, region) in wants {
                if self.films_asked.insert(film_key(&name, region)) {
                    self.ask(Job::Film(name, region));
                }
            }
            for l in &mut self.looks {
                l.3 = self.colours.get(&l.2).copied().or(l.3);
            }
            let guis = emitters
                .iter()
                .zip(&self.looks)
                .filter_map(|(e, l)| Screen::new(&e.frame, e.settings, Shows::Still(l.3?)));
            let films = self.films.values().flatten().filter_map(|f| {
                let colours = self
                    .film_colours
                    .get(&film_key(&f.name, f.region))?
                    .clone()?;
                Screen::new(&f.frame, f.settings, Shows::Film(f.name.clone(), colours))
            });
            self.screens = films.chain(guis).collect();
            self.groups = group(&self.screens);
            let film = |s: &usize| matches!(self.screens[*s].shows, Shows::Film(..));
            let playing = |g: &&usize| self.groups[**g].iter().any(film);
            self.playing = (0..self.groups.len()).filter(|g| playing(&g)).collect();
        }
        // One that only moved is written where it stands.
        let there = |slot: &u32| {
            let at = self.ids[..self.brushes].binary_search(slot).ok()?;
            Some((at, *self.glows.get(slot)?))
        };
        let moved: Option<Vec<_>> = lit.iter().map(there).collect();
        let restrung = std::mem::take(&mut self.restrung);
        if let Some(moved) = moved.filter(|_| !again && !restrung) {
            for (at, (row, size)) in moved {
                self.write(at, row, size);
            }
            // As they were, but for the films' frames.
            if self.clock != clock {
                self.clock = clock;
                self.play(clock);
            }
            return;
        }
        self.clock = clock;
        self.looked += self.glows.len() + self.strung.len() + self.groups.len();
        fio_prof::tally::rows(self.glows.len() + self.groups.len());
        let lights: Vec<(LightRow, f32)> = self
            .glows
            .values()
            .chain(self.strung.values())
            .copied()
            .chain(self.groups.iter().map(|g| shape(&self.screens, g, clock)))
            .collect();
        let brushes = self.glows.len() + self.strung.len();
        if brushes == self.brushes
            && lights.len() == self.rows.len()
            && lights
                .iter()
                .zip(self.rows.iter().zip(&self.sizes))
                .all(|(a, (r, s))| a.0 == *r && a.1 == *s)
        {
            return;
        }
        let reach = |rows: &[LightRow]| (rows.len(), rows.iter().map(|r| r[7]).sum::<f32>());
        let before = reach(&self.rows);
        (self.rows, self.sizes) = lights.into_iter().unzip();
        self.ids.clear();
        self.ids.extend(self.glows.keys());
        self.ids.extend(self.strung.keys());
        self.ids.extend((SCREEN..).take(self.groups.len()));
        self.brushes = brushes;
        self.version += 1;
        self.changes.all();
        self.lamps_version += (reach(&self.rows) != before) as u64;
    }

    /// The lights of the groups with a film in them, at `clock`.
    fn play(&mut self, clock: f64) {
        self.looked += self.playing.len();
        fio_prof::tally::rows(self.playing.len());
        for i in 0..self.playing.len() {
            let g = self.playing[i];
            let (row, size) = shape(&self.screens, &self.groups[g], clock);
            self.write(self.brushes + g, row, size);
        }
    }

    /// The light at `at` is this now.
    fn write(&mut self, at: usize, row: LightRow, size: f32) {
        if self.rows[at] == row && self.sizes[at] == size {
            return;
        }
        self.lamps_version += u64::from(self.rows[at][7] != row[7]);
        (self.rows[at], self.sizes[at]) = (row, size);
        self.version += 1;
        self.changes.note(at as u32);
        self.changes.trim(self.rows.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// Every thread of the background pool is free again once the lights
    /// asked for are measured: all of them meet.
    #[test]
    fn measuring_keeps_no_thread_of_the_pool() {
        let mut aux = AuxLights::default();
        let name = "no_such_picture.gif".to_string();
        aux.films_asked.insert(film_key(&name, None));
        aux.ask(Job::Film(name, None));
        let found = aux.worker.as_ref().expect("a worker").1.recv();
        aux.take(found.expect("measured"));
        assert!(!aux.measuring());
        let (began, met) = (Instant::now(), AtomicUsize::new(0));
        fio_par::background(|| {
            let all = fio_par::threads();
            fio_par::map_range(all, 1, |_| {
                met.fetch_add(1, Ordering::SeqCst);
                while met.load(Ordering::SeqCst) < all {
                    assert!(
                        began.elapsed() < Duration::from_secs(30),
                        "a thread is kept"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
        });
    }
}
