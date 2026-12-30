//! Point-light shadows, the data side (GPU-free, tested headless): which
//! lights get a shadow map and in which slot, which casters each map holds,
//! and when a map (or one face of it) must be drawn again. The GPU side is
//! the 3D view's shadow pass (`passes/shadows.rs`).
//!
//! Python reference: `engine/renderer/forward/lighting.py` and
//! `engine/renderer/hd_high/lighting.py` (`render_shadow_maps`,
//! `_cube_faces_touched`), `core/visibility.py` (`_shadow_caster_slots`,
//! `_casters_in_reach`, `_dense_shadow_model_slots`,
//! `_collect_dense_shadow_models`), `render_table._brush_class_bits`
//! (`CLASS_SHADOW_CASTER`) and `entity_table._light_shadow_filter`.
//!
//! * A light casts shadows when it is lit (`state`) and `casts_shadows`;
//!   up to [`MAX_SHADOW_LIGHTS`] get a map (two, as Settings has it: the
//!   owner), when more are in play those whose light reaches into the frame
//!   before all others, and of them the nearest ([`Picked::update_in`]). A
//!   light keeps its slot while it keeps a map.
//! * A map is drawn again only when its signature changes: the light's
//!   place, reach and map size, and the casters in its reach with their
//!   geometry (a brush's derived mesh, a model's shape). Only the cube faces
//!   a changed caster reaches, where it was or is, are drawn again
//!   (HD_High's `_cube_faces_touched`; the same depth either way, so
//!   Classic takes it too). A still frame draws nothing and uploads
//!   nothing.
//! * The brushes' triangles live in a pool of world-space positions, by
//!   object, rewritten in place when an object changes (as the scene's pools
//!   are); a light's map draws the spans of the casters in its reach. The
//!   models cast their own shape: their meshes are drawn over the brushes
//!   by the model pass (`ScenePass::draw_lamp_casters`), as into the sun's map.
//! * A brush drawn with a picture that has holes (`Textures::holes`: leaves,
//!   a grating) throws the shadow of the picture, where Python has its whole
//!   box do so (owner): its drawn faces, not its solid, are kept with their
//!   UVs in an array of their own and drawn with the alpha test of the lit
//!   pass ([`Caster::picture`]). What nobody sees of it (nodraw, caulk)
//!   throws nothing. No other brush is asked or drawn otherwise for it.
//! * What changed is handed on, never looked for: the scene and the entity
//!   table say which casters did, a pool which boxes they left and took
//!   ([`CasterPool::changes`]), and a map is touched by those in its reach
//!   ([`Drawn::follow`]). A light that comes or moves finds its casters by
//!   the cells they are filed in.

use fio_json::{Map, Value};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::cells::Cells;
use crate::lightgrid::Cone;
use fio_world::change_log::ChangeLog;

/// `shaders.MAX_SHADOW_LIGHTS`.
pub const MAX_SHADOW_LIGHTS: usize = 8;
/// Their slots, and one more, for the map a lamp that follows the sun is
/// about to have (`passes/shadows.rs`).
pub const SHADOW_SLOTS: usize = MAX_SHADOW_LIGHTS + 1;
/// `ForwardRenderer.SHADOW_MAP_SIZE`: `[Renderer] shadow_map_size`'s default.
pub const SHADOW_MAP_SIZE: u32 = 1024;
/// The range a Light's own `shadow_map_size` is clamped to.
pub const SHADOW_MAP_SIZE_MIN: f32 = 64.0;
pub const SHADOW_MAP_SIZE_MAX: f32 = 4096.0;
/// `engine.constants`: a light's filter when it sets none.
pub const SOFTNESS_DEFAULT: f32 = 1.25;
pub const BIAS_DEFAULT: f32 = 1.0;

/// `[Renderer] shadow_map_size` as the renderers take it: an int
/// (`config.getint`, 1024 when missing or not one), clamped to 256..2048.
pub fn renderer_map_size(setting: Option<&str>) -> u32 {
    let v = setting
        .and_then(|s| fio_geometry::py::py_int_str(s.trim()))
        .unwrap_or(SHADOW_MAP_SIZE as i64);
    v.clamp(256, 2048) as u32
}

/// `_light_bool(thing, key, default)`.
fn light_bool(props: &Map, key: &str, default: bool) -> bool {
    match props.get(key) {
        None => default,
        Some(Value::Str(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
    }
}

/// `_light_float(thing, key, default)`.
fn light_float(props: &Map, key: &str, default: f64) -> f64 {
    props
        .get(key)
        .and_then(fio_geometry::py::py_float)
        .unwrap_or(default)
}

/// A Light's or LightVolume's shadow: `None` when it casts none
/// (`light_casts_shadows`), else its `light_shadow` row
/// (`_light_shadow_filter`): softness, bias and map size, each clamped to
/// its range, 0 (the renderer's default) when unset, not positive or not a
/// number. As float32, as the column holds them.
pub fn light_shadow(props: &Map) -> Option<[f32; 3]> {
    if !light_bool(props, "casts_shadows", false) {
        return None;
    }
    let value = |key: &str, low: f64, high: f64| {
        let v = light_float(props, key, 0.0);
        if !v.is_finite() || v <= 0.0 {
            0.0
        } else {
            v.max(low).min(high) as f32
        }
    };
    Some([
        value("shadow_softness", 0.05, 16.0),
        value("shadow_bias", 0.05, 16.0),
        value("shadow_map_size", 64.0, 4096.0),
    ])
}

/// A shadow slot's map size: the light's own (`shadow_map_size`, clamped)
/// or the renderer's.
pub fn slot_size(filter: [f32; 3], default: u32) -> u32 {
    let authored = filter[2];
    if authored > 0.0 {
        authored.min(SHADOW_MAP_SIZE_MAX).max(SHADOW_MAP_SIZE_MIN) as u32
    } else {
        default
    }
}

/// A brush that casts shadows: its world-space triangles (every face of its
/// solid, caulk and tool faces too, as Python's unit cube and convex meshes
/// are), and its table box for the reach test.
#[derive(Clone, Debug, PartialEq)]
pub struct Caster {
    /// `RenderTable.center` and the largest of `half`.
    pub center: [f64; 3],
    pub reach: f64,
    /// The triangles' bounds (which cube faces a change reaches).
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    pub tris: Vec<[f32; 3]>,
    /// The triangles it is drawn with, where one of their pictures has
    /// holes: it throws the shadow of these. Empty for any other.
    pub picture: Vec<PictureCorner>,
}

/// A corner of a caster that throws its picture's shadow: where it is, its
/// UV and its texture's id.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PictureCorner {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub tex: u32,
}

impl Caster {
    /// This caster (as authored) carried by a Play runtime transform.
    pub fn posed(&self, pose: &crate::see_through::Pose) -> Caster {
        let carried = |p: &[f32; 3]| {
            let mut v = *p;
            pose.vertex(&mut v, false);
            v
        };
        let tris: Vec<[f32; 3]> = self.tris.iter().map(carried).collect();
        let corner = |c: &PictureCorner| PictureCorner {
            pos: carried(&c.pos),
            ..*c
        };
        let picture = self.picture.iter().map(corner).collect();
        let (lo, hi) = bounds(&tris);
        // A turn can widen the box: its reach is the turned triangles'.
        let reach = (0..3)
            .map(|k| f64::from(hi[k] - lo[k]) * 0.5)
            .fold(self.reach, f64::max);
        Caster {
            center: pose.point64(self.center),
            reach,
            lo,
            hi,
            tris,
            picture,
        }
    }
}

/// `CLASS_SHADOW_CASTER` over what the 3D view draws: a drawn brush
/// (`mapview::brush_drawn`: not hidden, disabled, a trigger, water, fog,
/// a gravity volume, clip or glass) that is not a glowing Glow brush nor a
/// subtract brush; `None` otherwise.
/// `curve`: a curve's tessellation ([`crate::curve_mesh::mesh`]).
pub fn caster_of(
    rec: &Map,
    flags: u16,
    curve: Option<&fio_geometry::patch_mesh::PatchMesh>,
) -> Option<Arc<Caster>> {
    if !crate::mapview::brush_drawn(rec, flags) {
        return None;
    }
    let glow = rec.get("shader").and_then(Value::as_str) == Some("Glow")
        && !rec.get("glow_off").is_some_and(Value::truthy);
    if glow || rec.get("operation").and_then(Value::as_str) == Some("subtract") {
        return None;
    }
    let solver = fio_geometry::brush::Solve;
    let mut tris = Vec::new();
    if let Some(m) = curve {
        tris = crate::curve_mesh::shadow_triangles(rec, m);
    } else {
        let shape = fio_geometry::brush::get_shape(rec, &solver)?;
        if !shape.is_valid() {
            return None;
        }
        for face in shape.faces() {
            let p = |i: u32| {
                let v = shape.mesh.verts[i as usize];
                [v.x as f32, v.y as f32, v.z as f32]
            };
            for t in 1..face.indices.len().saturating_sub(1) {
                tris.extend([
                    p(face.indices[0]),
                    p(face.indices[t]),
                    p(face.indices[t + 1]),
                ]);
            }
        }
    }
    if tris.is_empty() {
        return None;
    }
    let row = fio_sim::brush_table::resolve_row(rec, &solver, None);
    let b = row.bounds;
    let (lo, hi) = bounds(&tris);
    Some(Arc::new(Caster {
        center: [b[0], b[1], b[2]],
        reach: b[3].max(b[4]).max(b[5]),
        lo,
        hi,
        tris,
        picture: Vec::new(),
    }))
}

fn bounds<'a>(tris: impl IntoIterator<Item = &'a [f32; 3]>) -> ([f32; 3], [f32; 3]) {
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in tris {
        for a in 0..3 {
            lo[a] = lo[a].min(v[a]);
            hi[a] = hi[a].max(v[a]);
        }
    }
    (lo, hi)
}

/// A box's twelve triangles, about `c` with half extents `h`.
pub fn box_tris(c: [f64; 3], h: [f64; 3]) -> Vec<[f32; 3]> {
    let corner =
        |i: usize| [0, 1, 2].map(|a| (c[a] + if i >> a & 1 == 1 { h[a] } else { -h[a] }) as f32);
    // Each face as two triangles of its four corners (bit a: the + side).
    const FACES: [[usize; 4]; 6] = [
        [0, 2, 6, 4],
        [1, 5, 7, 3],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 1, 3, 2],
        [4, 6, 7, 5],
    ];
    let mut out = Vec::with_capacity(36);
    for f in FACES {
        out.extend([
            corner(f[0]),
            corner(f[1]),
            corner(f[2]),
            corner(f[0]),
            corner(f[2]),
            corner(f[3]),
        ]);
    }
    out
}

/// `_casters_in_reach`: a brush counts when the light reaches the sphere
/// of radius its largest half-extent about its centre.
pub fn brush_in_reach(center: [f64; 3], half: f64, light: [f64; 3], reach: f64) -> bool {
    let (dx, dy, dz) = (
        center[0] - light[0],
        center[1] - light[1],
        center[2] - light[2],
    );
    let limit = reach + half;
    dx * dx + dy * dy + dz * dz <= limit * limit
}

/// A light that casts shadows, as the frame has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLight {
    /// Its thing slot (the slot owner's key).
    pub key: u32,
    /// Its place in the packed light list (`None` past the shader's lights).
    pub packed: Option<usize>,
    pub pos: [f32; 3],
    /// `light_params[1]`.
    pub radius: f32,
    /// `light_shadow`.
    pub filter: [f32; 3],
    /// Only what stands before this plane casts a shadow in it
    /// (`portal_lights::plane`); none ([`ALL_OF_IT`]): all does.
    pub plane: [f32; 4],
    /// A Spotlight's cone (`lightgrid::spot_cone`): beside it the lamp sends
    /// no light, so its shadow is not looked up there and its map need hold
    /// nothing there ([`ShadowLight::lit`]).
    pub cone: Option<Cone>,
    /// It stands in for a sky cycle's sun (`fio_sim::sky_cycle::FOLLOWS_SUN`).
    pub follows: bool,
}

/// The plane everything stands before.
pub const ALL_OF_IT: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// The squares a side a face is looked at as, to find what of it a
/// Spotlight's cone falls on ([`ShadowLight::lit_rects`]).
pub const LIT_CELLS: usize = 48;

/// The matrix that undoes `m` (rows), if any does.
fn inverse(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let c = |a: usize, b: usize| {
        let (r0, r1) = ((a + 1) % 3, (a + 2) % 3);
        let (c0, c1) = ((b + 1) % 3, (b + 2) % 3);
        m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
    };
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    (det.abs() > 1e-12).then(|| std::array::from_fn(|i| std::array::from_fn(|j| c(j, i) / det)))
}

/// `FIO_SHADOW_CONES=0`: a Spotlight's map is drawn all round it, as it
/// was, to hold a picture or a frame's time against (and with
/// `FIO_SHADOW_WHOLE=1`, which is the maps as they first were).
fn cones() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let is = |name: &str, v: &str| std::env::var(name).is_ok_and(|x| x.trim() == v);
    *ON.get_or_init(|| !is("FIO_SHADOW_CONES", "0") && !is("FIO_SHADOW_WHOLE", "1"))
}

impl ShadowLight {
    /// Where the map of a Spotlight is ever read, `size` texels wide: its
    /// cone, and as far beside it as the widest filter's taps go (Classic's
    /// are the root of three times `softness` texels off, twice over for the
    /// rounding) and a degree more. None: all round it (no Spotlight, or one
    /// too wide to gain by it).
    pub fn lit(&self, size: u32) -> Option<Cone> {
        let softness = match self.filter[0] > 0.0 {
            true => self.filter[0],
            false => SOFTNESS_DEFAULT,
        };
        let more = 8.0 * softness.max(1.0) / size.max(1) as f32 + 0.02;
        self.cone.filter(|_| cones())?.wider(more)
    }

    /// Whether what is in `lo..hi` can throw a shadow that is ever seen:
    /// some of the ball about it is in [`Self::lit`]. (What a lamp lights is
    /// seen from the lamp past what shadows it, so that is in the cone too.)
    pub fn lights(&self, lo: [f32; 3], hi: [f32; 3], size: u32) -> bool {
        let Some(cone) = self.lit(size) else {
            return true;
        };
        let half = [0, 1, 2].map(|k| (hi[k] - lo[k]) * 0.5);
        let mid = [0, 1, 2].map(|k| lo[k] + half[k]);
        let r = half.iter().map(|h| h * h).sum::<f32>().sqrt();
        cone.out(mid) <= f64::from(r)
    }

    /// The part of each face of its map that is ever read, `[x0, y0, x1, y1]`
    /// in texels of a map `size` wide (as [`face_rect`]): none of a face the
    /// cone does not fall in. `None`: all of every face ([`Self::lit`]).
    ///
    /// Each face is looked at as [`LIT_CELLS`] squares a side: a square is
    /// read if the way to its middle is in the cone, taken wider by what a
    /// square is across.
    pub fn lit_rects(&self, size: u32) -> Option<[Option<[u32; 4]>; 6]> {
        let cone = self.lit(size)?;
        const N: usize = LIT_CELLS;
        let way = cone.way.map(f64::from);
        // (A square's half diagonal on the face, which is no less than the
        // angle it is seen under from the lamp.)
        let angle =
            f64::from(cone.sin).atan2(f64::from(cone.cos)) + std::f64::consts::SQRT_2 / N as f64;
        let cos = angle.min(std::f64::consts::PI).cos();
        let n = f64::from(size);
        Some(std::array::from_fn(|face| {
            // The face's matrix takes a way from the lamp to (x, y, w), and
            // (x / w, y / w) is where on the face: undone, a place on the
            // face is a way from the lamp.
            let m = face_view_proj(self.pos, self.far(), face);
            let row = |r: usize| [m[r], m[4 + r], m[8 + r]].map(f64::from);
            let back = inverse([row(0), row(1), row(3)])?;
            let (mut low, mut high) = ([N; 2], [0; 2]);
            for j in 0..N {
                for i in 0..N {
                    let at = |k: usize| (k as f64 + 0.5) / N as f64 * 2.0 - 1.0;
                    let (u, v) = (at(i), at(j));
                    let d = [0, 1, 2].map(|a| back[a][0] * u + back[a][1] * v + back[a][2]);
                    let long = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    let along = d[0] * way[0] + d[1] * way[1] + d[2] * way[2];
                    if along >= cos * long {
                        (low[0], high[0]) = (low[0].min(i), high[0].max(i + 1));
                        (low[1], high[1]) = (low[1].min(j), high[1].max(j + 1));
                    }
                }
            }
            if low[0] >= high[0] {
                return None;
            }
            // Clip space runs up, a map's rows down; two texels wider.
            let edge = |k: usize, pad: f64| ((k as f64 / N as f64) * n + pad).clamp(0.0, n);
            let (x0, x1) = (edge(low[0], -2.0).floor(), edge(high[0], 2.0).ceil());
            let (y0, y1) = (
                edge(N - high[1], -2.0).floor(),
                edge(N - low[1], 2.0).ceil(),
            );
            Some([x0 as u32, y0 as u32, x1 as u32, y1 as u32])
        }))
    }

    /// `max(radius, 1)`: the map's far plane and the reach of its casters.
    pub fn far(&self) -> f32 {
        self.radius.max(1.0)
    }
}

/// Where the light of thing `slot` stands in the packed list: after the
/// `before` entity lights of lower slots and the Effects' (`effects`, their
/// slots in order).
pub fn packed_place(before: usize, effects: &[usize], slot: usize) -> usize {
    before + effects.partition_point(|s| *s < slot)
}

/// The lights that get a map: all of them up to the budget, else the
/// budget's nearest the camera (a stable sort, as `np.argsort(kind='stable')`).
pub fn pick(lights: &[ShadowLight], camera: [f64; 3], budget: usize) -> Vec<ShadowLight> {
    pick_by(lights, &[camera], budget)
}

/// How far `l` is from the nearest of `eyes`, squared.
fn nearest2(l: &ShadowLight, eyes: &[[f64; 3]]) -> f64 {
    let d2 = |eye: &[f64; 3]| {
        let d = [0, 1, 2].map(|a| l.pos[a] as f64 - eye[a]);
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
    };
    eyes.iter().map(d2).fold(f64::INFINITY, f64::min)
}

/// [`pick`] for a picture seen by more eyes than one (the player's, and
/// where the player stands to what each portal shows): the budget's nearest
/// any of them. One set for the whole picture: were each view to pick its
/// own, a view would take the maps of another's lamps and have them drawn
/// again, and the other take them back, every frame (Rust only).
pub fn pick_by(lights: &[ShadowLight], eyes: &[[f64; 3]], budget: usize) -> Vec<ShadowLight> {
    fio_prof::tally::rows(lights.len());
    if lights.len() <= budget {
        return lights.to_vec();
    }
    let mut order: Vec<(f64, usize)> = lights
        .iter()
        .enumerate()
        .map(|(i, l)| (nearest2(l, eyes), i))
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    order
        .into_iter()
        .take(budget)
        .map(|(_, i)| lights[i])
        .collect()
}

/// [`pick`]'s lights, kept while they must be the same ones: until the lights
/// change, or the camera has gone so far that another could be nearer.
#[derive(Clone, Debug)]
pub struct Picked {
    pub lights: Vec<ShadowLight>,
    /// How many at most ([`Picked::set_budget`]).
    budget: usize,
    /// The lights' version, where the eyes were and how far each may go.
    from: Option<(u64, Vec<[f64; 3]>, f64)>,
    /// The lights' version and the view [`Picked::update_in`] looked at last.
    view: Option<(u64, [u32; 16])>,
    /// Lights measured by the last call (tests).
    pub looked: usize,
}

impl Default for Picked {
    fn default() -> Picked {
        Picked {
            lights: Vec::new(),
            budget: MAX_SHADOW_LIGHTS,
            from: None,
            view: None,
            looked: 0,
        }
    }
}

impl Picked {
    /// The lamps that may cast shadows at once: 1 to [`MAX_SHADOW_LIGHTS`].
    pub fn set_budget(&mut self, budget: usize) {
        self.budget = budget.clamp(1, MAX_SHADOW_LIGHTS);
        (self.from, self.view) = (None, None);
    }

    /// Whether a user has fewer lamps cast shadows than Fio can.
    pub fn held_back(&self) -> bool {
        self.budget < MAX_SHADOW_LIGHTS
    }

    /// Bring them up to date with `lights` (of `version`) seen from `camera`.
    pub fn update(&mut self, lights: &[ShadowLight], version: u64, camera: [f64; 3]) {
        self.update_by(lights, version, &[camera]);
    }

    /// [`Self::update`] for what `frame` shows, which `eye` looks at: the
    /// lights that reach into it go first, the nearest before the rest, and
    /// what they leave of the budget goes to the nearest of the others (a
    /// mirror or a portal may show those). So a lamp behind the player never
    /// has the map of one in the picture (the owner, 2026-12-30). A light
    /// that has a map is in the frame a little longer than one that has none:
    /// at its very edge they would take each other's every other frame.
    pub fn update_in(
        &mut self,
        lights: &[ShadowLight],
        version: u64,
        eye: [f64; 3],
        (frame, matrix): (&crate::in_view::Seen, &[f32; 16]),
    ) {
        if lights.len() <= self.budget {
            self.view = None;
            return self.update_by(lights, version, &[eye]);
        }
        self.looked = 0;
        let view = Some((version, matrix.map(f32::to_bits)));
        if self.view == view {
            return;
        }
        fio_prof::tally::rows(lights.len());
        self.looked = lights.len();
        let mut order: Vec<(bool, f64, usize)> = lights
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let held = self.lights.iter().any(|p| p.key == l.key);
                let wide = if held { 1.1 } else { 1.0 };
                let out = !frame.meets_ball(l.pos.map(f64::from), f64::from(l.far()) * wide);
                (out, nearest2(l, &[eye]), i)
            })
            .collect();
        order.sort_by(|a, b| {
            (a.0.cmp(&b.0))
                .then(a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
        });
        let first = order.iter().take(self.budget);
        self.lights = first.map(|(.., i)| lights[*i]).collect();
        (self.view, self.from) = (view, None);
    }

    /// [`Self::update`] for a picture seen by `eyes` ([`pick_by`]).
    pub fn update_by(&mut self, lights: &[ShadowLight], version: u64, eyes: &[[f64; 3]]) {
        self.looked = 0;
        let gone = |a: &[f64; 3], b: &[f64; 3]| {
            let d = [0, 1, 2].map(|k| a[k] - b[k]);
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        };
        if let Some((v, at, room)) = &self.from {
            // (As many eyes as there were, none of them gone far.)
            let near = |(a, b): (&[f64; 3], &[f64; 3])| gone(a, b) < *room || a == b;
            if *v == version && at.len() == eyes.len() && at.iter().zip(eyes).all(near) {
                return;
            }
        }
        self.looked = lights.len();
        self.lights = pick_by(lights, eyes, self.budget);
        // No light comes nearer, or goes farther, by more than an eye went:
        // the set stands for half the way between its last and the next. (A
        // little less, for the rounding.)
        let far = |l: &ShadowLight| nearest2(l, eyes).sqrt();
        let room = if lights.len() <= self.budget {
            f64::INFINITY
        } else {
            let last = self.lights.last().map_or(0.0, far);
            let picked = |l: &&ShadowLight| !self.lights.iter().any(|p| p.key == l.key);
            let next = lights
                .iter()
                .filter(picked)
                .map(far)
                .fold(f64::INFINITY, f64::min);
            (next - last) * 0.499
        };
        self.from = Some((version, eyes.to_vec(), room));
    }
}

/// The slots' owners (`_shadow_slot_owner`): a light keeps its slot while
/// it is picked; a newly picked light takes the first free one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlotOwners {
    pub owner: [Option<u32>; SHADOW_SLOTS],
}

impl SlotOwners {
    /// Assign `keys` (in order); returns each key's slot and the slots set
    /// free or newly taken (their maps hold nothing of their light).
    pub fn assign(&mut self, keys: &[u32]) -> (Vec<(u32, usize)>, Vec<usize>) {
        let mut fresh = Vec::new();
        for s in 0..SHADOW_SLOTS {
            if let Some(k) = self.owner[s] {
                if !keys.contains(&k) {
                    self.owner[s] = None;
                    fresh.push(s);
                }
            }
        }
        let mut out = Vec::new();
        for &k in keys {
            if let Some(s) = self.owner.iter().position(|&o| o == Some(k)) {
                out.push((k, s));
            }
        }
        for &k in keys {
            if out.iter().any(|&(o, _)| o == k) {
                continue;
            }
            if let Some(s) = self.owner.iter().position(Option::is_none) {
                self.owner[s] = Some(k);
                fresh.push(s);
                out.push((k, s));
            }
        }
        // In the keys' order, as `light_slot` is walked.
        out.sort_by_key(|&(k, _)| keys.iter().position(|&x| x == k));
        (out, fresh)
    }

    pub fn clear(&mut self) {
        self.owner = [None; SHADOW_SLOTS];
    }
}

/// The part of a face's map a box can show in: `[x0, y0, x1, y1]` in texels
/// from the top left of a map `size` wide, two texels wider each way than its
/// corners fall, by the face's own matrix ([`face_view_proj`]). All of the
/// face when a corner is beside or behind the light; `None` when the box is
/// wholly behind it or beside the face.
pub fn face_rect(
    (lo, hi): &([f32; 3], [f32; 3]),
    l: [f32; 3],
    far: f32,
    face: usize,
    size: u32,
) -> Option<[u32; 4]> {
    let m = face_view_proj(l, far, face);
    let clip = |p: [f32; 3], r: usize| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    let (mut ahead, mut beside) = (0, false);
    for i in 0..8 {
        let p = [0, 1, 2].map(|a| if i >> a & 1 == 0 { lo[a] } else { hi[a] });
        let w = clip(p, 3);
        // (A hundredth of a unit from the light's own plane is beside it.)
        if w <= 0.01 {
            beside = true;
            continue;
        }
        ahead += 1;
        for k in 0..2 {
            let v = clip(p, k) / w;
            low[k] = low[k].min(v);
            high[k] = high[k].max(v);
        }
    }
    if ahead == 0 {
        return None;
    }
    if beside {
        return Some([0, 0, size, size]);
    }
    let n = size as f32;
    // Clip space runs up, a map's rows down.
    let px = |v: f32| (v * 0.5 + 0.5) * n;
    let py = |v: f32| (0.5 - v * 0.5) * n;
    let edge = |v: f32, pad: f32| (v + pad).clamp(0.0, n);
    let (x0, x1) = (
        edge(px(low[0]).floor(), -2.0),
        edge(px(high[0]).ceil(), 2.0),
    );
    let (y0, y1) = (
        edge(py(high[1]).floor(), -2.0),
        edge(py(low[1]).ceil(), 2.0),
    );
    (x0 < x1 && y0 < y1).then_some([x0 as u32, y0 as u32, x1 as u32, y1 as u32])
}

/// Whether what the face of a light at `l` reaching `far` lights may be
/// within `reach` of `eye`: its 90-degree pyramid, and the light's reach,
/// against the ball round the eye. Never no for what is; sometimes yes for
/// what is not (beside the pyramid's edges).
pub fn face_near(l: [f32; 3], far: f32, face: usize, eye: [f64; 3], reach: f64) -> bool {
    let c = [0, 1, 2].map(|a| eye[a] - f64::from(l[a]));
    let away = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    if away > f64::from(far) + reach {
        return false;
    }
    let axis = face / 2;
    let along = if face % 2 == 0 { c[axis] } else { -c[axis] };
    // Inside each of the four sides, or no further out than the reach.
    let out = reach * std::f64::consts::SQRT_2;
    [(axis + 1) % 3, (axis + 2) % 3]
        .iter()
        .all(|&b| along - c[b].abs() >= -out)
}

/// `_cube_faces_touched`: the cube faces (+X, -X, +Y, -Y, +Z, -Z) of the
/// map of a light at `l` reaching `far` that any of `boxes` (world bounds,
/// low and high) reaches. A face sees the 90-degree pyramid about its
/// axis; a box wholly beyond `far` reaches none (its depth is the clear's).
pub fn faces_touched(boxes: &[([f32; 3], [f32; 3])], l: [f64; 3], far: f64) -> [bool; 6] {
    let mut faces = [false; 6];
    for (lo, hi) in boxes {
        let c = [0, 1, 2].map(|a| (lo[a] as f64 + hi[a] as f64) * 0.5 - l[a]);
        let h = [0, 1, 2].map(|a| (hi[a] as f64 - lo[a] as f64) * 0.5);
        // Widened for the single-precision transforms the GPU applies.
        let pad = 1.0 + 1e-4 * (c[0].abs() + c[1].abs() + c[2].abs() + h[0] + h[1] + h[2]);
        let low = [0, 1, 2].map(|a| c[a] - h[a] - pad);
        let high = [0, 1, 2].map(|a| c[a] + h[a] + pad);
        let near: f64 = (0..3).map(|a| 0f64.max(low[a]).min(high[a]).powi(2)).sum();
        if near > far * far {
            continue;
        }
        for axis in 0..3 {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            for (face, reach) in [(2 * axis, high[axis]), (2 * axis + 1, -low[axis])] {
                if reach > 0.0
                    && low[a] <= reach
                    && high[a] >= -reach
                    && low[b] <= reach
                    && high[b] >= -reach
                {
                    faces[face] = true;
                }
            }
        }
    }
    faces
}

/// Whether what is in `lo..hi` casts a shadow in the light of `l`: some of it
/// is within the light's reach. (Its map is given more: a model within twice
/// the reach, a brush by the ball about it.)
fn casts(lo: [f32; 3], hi: [f32; 3], l: &ShadowLight) -> bool {
    let gap = |a: usize| f64::from((lo[a] - l.pos[a]).max(l.pos[a] - hi[a]).max(0.0));
    (0..3).map(|a| gap(a).powi(2)).sum::<f64>() < f64::from(l.far()).powi(2)
}

/// The view-projection of cube face `face` of a light at `l` with far
/// plane `far`, in wgpu's clip space: Python's
/// `perspective(90, 1, max(far * 0.002, 1), far) * lookAt(l, l + dir, up)`
/// with depth in 0..1 (the same clipping volume) and y turned over, so row
/// 0 of the face holds what GL's row 0 holds and the lookup (`fio_cube`)
/// is the GL cube map's.
pub fn face_view_proj(l: [f32; 3], far: f32, face: usize) -> [f32; 16] {
    const DIRS: [([f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
        ([0.0, 0.0, -1.0], [0.0, -1.0, 0.0]),
    ];
    let (f, up) = DIRS[face];
    // glm.lookAt (right-handed): s = f x up, u = s x f.
    let s = [
        f[1] * up[2] - f[2] * up[1],
        f[2] * up[0] - f[0] * up[2],
        f[0] * up[1] - f[1] * up[0],
    ];
    let u = [
        s[1] * f[2] - s[2] * f[1],
        s[2] * f[0] - s[0] * f[2],
        s[0] * f[1] - s[1] * f[0],
    ];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // Rows of the view matrix.
    let view = [
        [s[0], s[1], s[2], -dot(s, l)],
        [u[0], u[1], u[2], -dot(u, l)],
        [-f[0], -f[1], -f[2], dot(f, l)],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let far = far.max(1.0);
    let near = (far * 0.002).max(1.0);
    // tan(45 deg) = 1; depth 0..1 (right-handed, zero to one), y flipped.
    let a = far / (near - far);
    let proj = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0, 0.0, a, a * near],
        [0.0, 0.0, -1.0, 0.0],
    ];
    // Column-major proj * view.
    let mut m = [0.0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            m[c * 4 + r] = (0..4).map(|k| proj[r][k] * view[k][c]).sum();
        }
    }
    m
}

/// One caster in the pool: where its triangles are, and what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Bumped (from the pool's counter) whenever its geometry changes.
    pub stamp: u64,
    pub center: [f64; 3],
    /// Its largest half extent.
    pub half: f64,
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    /// Its vertices in the pool's `solids`, or its `pictures`, and the span
    /// it owns there.
    pictured: bool,
    pub start: u32,
    pub len: u32,
    cap: u32,
    /// What it was made from, told from others by where it is: held, so that
    /// no later one can be made in its place and pass for it (a pool does
    /// not follow the scene while no light casts shadows).
    source: Arc<Caster>,
}

impl Entry {
    /// Whether a light at `l` reaching `reach` takes it.
    fn in_reach(&self, l: [f64; 3], reach: f64) -> bool {
        brush_in_reach(self.center, self.half, l, reach)
    }
}

/// A caster's key: a brush slot.
pub type CasterKey = u64;

/// A caster that changed: its key, and the bounds it left or took (each a
/// change of its own).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub key: CasterKey,
    pub lo: [f32; 3],
    pub hi: [f32; 3],
}

/// Triangles in one array, each caster's in a span it owns.
#[derive(Default)]
pub struct Spans<V> {
    pub data: Vec<V>,
    retired: usize,
    dirty: Vec<Range<usize>>,
    full: bool,
}

/// Casters' triangles by object (see the module docs): a pool is of brushes
/// or of models, not of both.
#[derive(Default)]
pub struct CasterPool {
    /// Those of the casters that are solid, and of those that throw their
    /// picture's shadow.
    pub solids: Spans<[f32; 3]>,
    pub pictures: Spans<PictureCorner>,
    pub entries: HashMap<CasterKey, Entry>,
    /// Which came, went or changed; its version moves with each.
    pub changes: ChangeLog<Moved>,
    cells: Cells<CasterKey>,
    stamps: u64,
    /// Keys seen by the scan in progress.
    seen: Vec<CasterKey>,
    /// Casters and cells looked at so far (tests).
    pub looked: std::cell::Cell<usize>,
}

impl<V: Copy + Default> Spans<V> {
    /// Put `tris` in the span `old` (its start and room) if they fit, else in
    /// a new one: where they are, and the room there.
    fn put(&mut self, old: Option<(u32, u32)>, tris: &[V]) -> (u32, u32) {
        let n = tris.len() as u32;
        let (start, cap) = match old {
            Some((start, cap)) if n <= cap => (start, cap),
            old => {
                if let Some((start, cap)) = old {
                    self.retire(start, cap);
                }
                let start = self.data.len() as u32;
                self.data.resize(self.data.len() + n as usize, V::default());
                (start, n)
            }
        };
        let (a, c) = (start as usize, cap as usize);
        self.data[a..a + n as usize].copy_from_slice(tris);
        self.data[a + n as usize..a + c].fill(V::default());
        if !self.full {
            self.dirty.push(a..a + c);
        }
        (start, cap)
    }

    fn retire(&mut self, start: u32, cap: u32) {
        let r = start as usize..(start + cap) as usize;
        self.data[r.clone()].fill(V::default());
        self.retired += cap as usize;
        if !self.full {
            self.dirty.push(r);
        }
    }

    /// Whether half of it is retired, so that it is time to lay it out again.
    fn is_loose(&self) -> bool {
        self.retired > 4096 && self.retired * 2 > self.data.len()
    }

    /// Lay `entries` (all that have a span in it) out again.
    fn compact<'a>(&mut self, entries: impl Iterator<Item = &'a mut Entry>) {
        let mut data = Vec::with_capacity(self.data.len() - self.retired);
        for e in entries {
            let (a, n) = (e.start as usize, e.len as usize);
            let start = data.len() as u32;
            data.extend_from_slice(&self.data[a..a + n]);
            e.start = start;
            e.cap = e.len;
        }
        self.data = data;
        self.retired = 0;
        self.upload_all();
    }

    /// What to upload since the last call: `None` nothing, an empty list
    /// everything, else the ranges (merged).
    pub fn take_uploads(&mut self) -> Option<Vec<Range<usize>>> {
        if std::mem::take(&mut self.full) {
            self.dirty.clear();
            return Some(Vec::new());
        }
        if self.dirty.is_empty() {
            return None;
        }
        let mut r = std::mem::take(&mut self.dirty);
        r.sort_by_key(|x| x.start);
        let mut out: Vec<Range<usize>> = Vec::with_capacity(r.len());
        for x in r {
            match out.last_mut() {
                Some(l) if x.start <= l.end => l.end = l.end.max(x.end),
                _ => out.push(x),
            }
        }
        Some(out)
    }

    /// Force a full upload (a new GPU buffer).
    pub fn upload_all(&mut self) {
        self.full = true;
        self.dirty.clear();
    }
}

impl CasterPool {
    fn place(&mut self, key: CasterKey, c: &Arc<Caster>) {
        let pictured = !c.picture.is_empty();
        let (lo, hi) = match pictured {
            true => bounds(c.picture.iter().map(|v| &v.pos)),
            false => bounds(&c.tris),
        };
        self.stamps += 1;
        let stamp = self.stamps;
        let mut old = self.take(key);
        if let Some(e) = old.take_if(|e| e.pictured != pictured) {
            self.retire(&e);
        }
        let old = old.map(|e| (e.start, e.cap));
        let (n, (start, cap)) = match pictured {
            true => (c.picture.len(), self.pictures.put(old, &c.picture)),
            false => (c.tris.len(), self.solids.put(old, &c.tris)),
        };
        self.entries.insert(
            key,
            Entry {
                stamp,
                center: c.center,
                half: c.reach,
                lo,
                hi,
                pictured,
                start,
                len: n as u32,
                cap,
                source: Arc::clone(c),
            },
        );
        self.cells.insert(c.center, c.reach, key);
        self.changes.note(Moved { key, lo, hi });
    }

    /// Take `key` out of the entries and its cell, noting the bounds it left.
    fn take(&mut self, key: CasterKey) -> Option<Entry> {
        let e = self.entries.remove(&key)?;
        self.cells.remove(e.center, e.half, key);
        self.changes.note(Moved {
            key,
            lo: e.lo,
            hi: e.hi,
        });
        Some(e)
    }

    fn retire(&mut self, e: &Entry) {
        match e.pictured {
            true => self.pictures.retire(e.start, e.cap),
            false => self.solids.retire(e.start, e.cap),
        }
    }

    fn remove(&mut self, key: CasterKey) {
        if let Some(e) = self.take(key) {
            self.retire(&e);
        }
    }

    /// Take the brushes' casters (`(slot, caster)` of every drawn caster):
    /// a caster whose `Arc` is the one held keeps its place and stamp.
    pub fn sync_brushes<'a>(&mut self, casters: impl Iterator<Item = (u32, &'a Arc<Caster>)>) {
        self.seen.clear();
        for (slot, c) in casters {
            self.seen.push(slot as u64);
            self.sync_brush(slot, Some(c));
        }
        self.sweep();
    }

    /// Take one brush's caster, or that it has none.
    pub fn sync_brush(&mut self, slot: u32, caster: Option<&Arc<Caster>>) {
        let key = slot as u64;
        self.looked.set(self.looked.get() + 1);
        let Some(c) = caster else {
            return self.remove(key);
        };
        let held = |e: &Entry| Arc::ptr_eq(&e.source, c);
        if self.entries.get(&key).is_some_and(held) {
            return;
        }
        self.place(key, c);
    }

    /// Whether it holds just these brushes' casters (a debug build's check of
    /// one that followed the changes).
    pub fn holds<'a>(&self, casters: impl Iterator<Item = (u32, &'a Arc<Caster>)>) -> bool {
        let mut n = 0;
        let held = |(slot, c): (u32, &'a Arc<Caster>)| {
            let e = self.entries.get(&u64::from(slot));
            n += 1;
            e.is_some_and(|e| Arc::ptr_eq(&e.source, c))
        };
        casters.map(held).fold(true, |all, one| all & one) && n == self.entries.len()
    }

    /// Drop the entries of one kind the last scan did not see.
    fn sweep(&mut self) {
        fio_prof::tally::rows(self.entries.len());
        self.seen.sort_unstable();
        let gone: Vec<CasterKey> = self
            .entries
            .iter()
            .filter(|(k, _)| self.seen.binary_search(k).is_err())
            .map(|(k, _)| *k)
            .collect();
        for k in gone {
            self.remove(k);
        }
        self.looked.set(self.looked.get() + self.entries.len());
        self.tidy();
    }

    /// Lay the triangles out again once half of them are retired; after any
    /// casters were taken.
    pub fn tidy(&mut self) {
        self.changes.trim(0);
        for pictured in [false, true] {
            let loose = match pictured {
                true => self.pictures.is_loose(),
                false => self.solids.is_loose(),
            };
            if !loose {
                continue;
            }
            let of = |(_, e): &(&CasterKey, &mut Entry)| e.pictured == pictured;
            let mut held: Vec<_> = self.entries.iter_mut().filter(of).collect();
            held.sort_unstable_by_key(|(k, _)| **k);
            let held = held.into_iter().map(|(_, e)| e);
            match pictured {
                true => self.pictures.compact(held),
                false => self.solids.compact(held),
            }
        }
    }

    /// The casters a light at `l` reaching `reach` takes, sorted by key, from
    /// the cells they may be in.
    pub fn in_reach(&self, l: [f64; 3], reach: f64) -> Vec<CasterKey> {
        let mut out: Vec<CasterKey> = Vec::new();
        let mut looked = 0;
        let cells = self.cells.near(l, reach, |keys| {
            looked += keys.len();
            let near = |k: &&CasterKey| self.entries[*k].in_reach(l, reach);
            out.extend(keys.iter().filter(near));
        });
        looked += cells;
        fio_prof::tally::rows(looked);
        self.looked.set(self.looked.get() + looked);
        out.sort_unstable();
        out
    }

    /// The vertex runs of `keys` (adjacent spans merged) in `solids`, or in
    /// `pictures`.
    pub fn runs(&self, keys: &[CasterKey], pictured: bool) -> Vec<Range<u32>> {
        let mut spans: Vec<Range<u32>> = keys
            .iter()
            .filter_map(|k| self.entries.get(k))
            .filter(|e| e.pictured == pictured)
            .map(|e| e.start..e.start + e.len)
            .collect();
        spans.sort_by_key(|r| r.start);
        let mut out: Vec<Range<u32>> = Vec::with_capacity(spans.len());
        for r in spans {
            match out.last_mut() {
                Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
                _ => out.push(r),
            }
        }
        out
    }
}

/// A box in the world: its low and high corner.
pub type Box3 = ([f32; 3], [f32; 3]);

/// What a light's map was drawn from: the light, its map size and its
/// casters with their stamps and bounds (the bounds say which faces a
/// change reaches).
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub light: [u32; 12],
    pub size: u32,
    pub casters: Vec<(CasterKey, u64, [f32; 3], [f32; 3])>,
    /// How many of them are in the light's reach, and so cast a shadow in it:
    /// kept as they come and go, for the System Monitor.
    pub shadows: u32,
}

/// The light's place, reach, plane and cone, as a map is known by.
fn light_key(l: &ShadowLight) -> [u32; 12] {
    let ([x, y, z], [a, b, c, d]) = (l.pos, l.plane);
    let cone = l.cone.filter(|_| cones());
    let [wx, wy, wz] = cone.map_or([0.0; 3], |c| c.way);
    let cos = cone.map_or(-1.0, |c| c.cos);
    [x, y, z, l.radius, a, b, c, d, wx, wy, wz, cos].map(f32::to_bits)
}

impl Drawn {
    /// What the map of `l` would be drawn from now.
    pub fn now(pool: &CasterPool, l: &ShadowLight, size: u32) -> Drawn {
        let mut keys = pool.in_reach(l.pos.map(f64::from), l.far() as f64);
        // (Of a Spotlight's reach, what is in its cone.)
        keys.retain(|k| (pool.entries.get(k)).is_some_and(|e| l.lights(e.lo, e.hi, size)));
        Drawn::of(pool, l, size, &keys)
    }

    /// Whether it is still of this light, at this size.
    pub fn is_of(&self, l: &ShadowLight, size: u32) -> bool {
        self.light == light_key(l) && self.size == size
    }

    /// Take what `pool` changed: the casters of `moved` that came in reach
    /// of the light, left it or changed in it. Returns the faces they reach,
    /// to be drawn again.
    pub fn follow(&mut self, pool: &CasterPool, moved: &[Moved], l: &ShadowLight) -> [bool; 6] {
        let boxes = self.follow_boxes(pool, moved, l);
        faces_touched(&boxes, l.pos.map(f64::from), l.far() as f64)
    }

    /// [`Drawn::follow`], giving the bounds of what came, went or changed
    /// (where it was and where it is): the parts of the map to draw again.
    pub fn follow_boxes(
        &mut self,
        pool: &CasterPool,
        moved: &[Moved],
        l: &ShadowLight,
    ) -> Vec<([f32; 3], [f32; 3])> {
        let mut boxes = Vec::new();
        self.follow_each(pool, moved, l, |_, was, now| {
            boxes.extend(was);
            boxes.extend(now);
        });
        boxes
    }

    /// [`Drawn::follow_boxes`], caster by caster: where each was (if the map
    /// held it) and where it is (if it holds it now).
    pub fn follow_each(
        &mut self,
        pool: &CasterPool,
        moved: &[Moved],
        l: &ShadowLight,
        mut each: impl FnMut(CasterKey, Option<Box3>, Option<Box3>),
    ) {
        let at = l.pos.map(f64::from);
        pool.looked.set(pool.looked.get() + moved.len());
        for m in moved {
            let held = self.casters.binary_search_by_key(&m.key, |c| c.0);
            let now = pool.entries.get(&m.key);
            let size = self.size;
            let now = now.filter(|e| e.in_reach(at, l.far() as f64) && l.lights(e.lo, e.hi, size));
            if let Ok(i) = held {
                self.shadows -= u32::from(casts(self.casters[i].2, self.casters[i].3, l));
            }
            self.shadows += u32::from(now.is_some_and(|e| casts(e.lo, e.hi, l)));
            match (held, now) {
                (Ok(i), Some(e)) if self.casters[i].1 != e.stamp => {
                    let was = (self.casters[i].2, self.casters[i].3);
                    each(m.key, Some(was), Some((e.lo, e.hi)));
                    self.casters[i] = (m.key, e.stamp, e.lo, e.hi);
                }
                (Ok(i), None) => {
                    let c = self.casters.remove(i);
                    each(m.key, Some((c.2, c.3)), None);
                }
                (Err(i), Some(e)) => {
                    each(m.key, None, Some((e.lo, e.hi)));
                    self.casters.insert(i, (m.key, e.stamp, e.lo, e.hi));
                }
                _ => {}
            }
        }
    }

    pub fn of(pool: &CasterPool, l: &ShadowLight, size: u32, keys: &[CasterKey]) -> Drawn {
        let casters: Vec<_> = keys
            .iter()
            .filter_map(|k| pool.entries.get(k).map(|e| (*k, e.stamp, e.lo, e.hi)))
            .collect();
        let shadows = casters.iter().filter(|c| casts(c.2, c.3, l)).count() as u32;
        Drawn {
            light: light_key(l),
            size,
            casters,
            shadows,
        }
    }

    /// The faces to draw again to go from `self` (what the map holds) to
    /// `next`: none when they are the same, all when the light or its size
    /// changed, else those a caster that came, went or changed reaches.
    pub fn faces_to(&self, next: &Drawn, l: &ShadowLight) -> [bool; 6] {
        if self == next {
            return [false; 6];
        }
        if self.light != next.light || self.size != next.size {
            return [true; 6];
        }
        let mut boxes = Vec::new();
        let (mut i, mut j) = (0, 0);
        let (a, b) = (&self.casters, &next.casters);
        while i < a.len() || j < b.len() {
            match (a.get(i), b.get(j)) {
                (Some(x), Some(y)) if x.0 == y.0 => {
                    if x.1 != y.1 {
                        boxes.push((x.2, x.3));
                        boxes.push((y.2, y.3));
                    }
                    i += 1;
                    j += 1;
                }
                (Some(x), Some(y)) if x.0 < y.0 => {
                    boxes.push((x.2, x.3));
                    i += 1;
                }
                (Some(x), None) => {
                    boxes.push((x.2, x.3));
                    i += 1;
                }
                (_, Some(y)) => {
                    boxes.push((y.2, y.3));
                    j += 1;
                }
                (None, None) => break,
            }
        }
        let p = [0, 1, 2].map(|a| l.pos[a] as f64);
        faces_touched(&boxes, p, l.far() as f64)
    }
}

/// `[Renderer] shadows_enabled`: on until the user switches it off (Fio never
/// does, on no machine). How fine they are is `graphics`' to say.
pub fn read_settings(text: &str) -> bool {
    crate::settings::get_ini(text, "Renderer", "shadows_enabled")
        .and_then(|v| crate::settings::parse_bool(&v))
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(json: &str) -> Map {
        match fio_json::parse(json).unwrap() {
            Value::Object(m) => m,
            _ => panic!(),
        }
    }

    /// An Effect placed before a lamp once gave the lamp's shadow away.
    #[test]
    fn effects_lights_move_the_lamps_after_them() {
        assert_eq!(packed_place(1, &[], 5), 1);
        assert_eq!(packed_place(1, &[0, 3, 9], 5), 3);
        assert_eq!(packed_place(0, &[7], 5), 0);
    }

    /// Fio never switches shadows off: only the user's own setting does.
    #[test]
    fn shadows_are_on_unless_switched_off_by_hand() {
        for text in [
            "",
            "[Renderer]\nlowpower_mode = True\n",
            "[Renderer]\nshadows_enabled = maybe\n",
            "[Renderer]\nshadows_enabled = True\n",
        ] {
            assert!(read_settings(text), "{text:?}");
        }
        assert!(!read_settings("[Renderer]\nshadows_enabled = False\n"));
    }

    #[test]
    fn light_shadow_filter_as_entity_table() {
        assert_eq!(light_shadow(&map(r#"{}"#)), None);
        assert_eq!(light_shadow(&map(r#"{"casts_shadows": "off"}"#)), None);
        assert_eq!(
            light_shadow(&map(r#"{"casts_shadows": true}"#)),
            Some([0.0; 3])
        );
        assert_eq!(
            light_shadow(&map(
                r#"{"casts_shadows": "Yes", "shadow_softness": 0.6, "shadow_bias": "100", "shadow_map_size": 10}"#
            )),
            Some([0.6, 16.0, 64.0])
        );
        assert_eq!(
            light_shadow(&map(
                r#"{"casts_shadows": 1, "shadow_softness": "x", "shadow_bias": -1, "shadow_map_size": 0}"#
            )),
            Some([0.0; 3])
        );
        assert_eq!(slot_size([0.0, 0.0, 0.0], 1024), 1024);
        assert_eq!(slot_size([0.0, 0.0, 300.5], 1024), 300);
        assert_eq!(renderer_map_size(Some("4096")), 2048);
        assert_eq!(renderer_map_size(Some("x")), 1024);
        assert_eq!(renderer_map_size(Some(" 512 ")), 512);
        assert_eq!(renderer_map_size(None), 1024);
    }

    fn light(key: u32, x: f32) -> ShadowLight {
        ShadowLight {
            key,
            packed: Some(key as usize),
            pos: [x, 0.0, 0.0],
            radius: 100.0,
            filter: [0.0; 3],
            plane: ALL_OF_IT,
            cone: None,
            follows: false,
        }
    }

    #[test]
    fn nearest_lights_take_the_budget_and_keep_their_slots() {
        let lights: Vec<_> = (0..10).map(|k| light(k, 100.0 - 10.0 * k as f32)).collect();
        let picked = pick(&lights, [0.0; 3], MAX_SHADOW_LIGHTS);
        // The nearest eight, in distance order (ties by list order).
        let keys: Vec<u32> = picked.iter().map(|l| l.key).collect();
        assert_eq!(keys, vec![9, 8, 7, 6, 5, 4, 3, 2]);
        let mut owners = SlotOwners::default();
        let (slots, fresh) = owners.assign(&keys);
        assert_eq!(slots[0], (9, 0));
        assert_eq!(fresh.len(), 8);
        // Light 9 goes, light 1 comes: everyone else keeps their slot.
        let next = [8, 7, 6, 5, 4, 3, 2, 1];
        let (slots, fresh) = owners.assign(&next);
        assert_eq!(fresh, vec![0, 0]);
        assert_eq!(
            slots,
            vec![
                (8, 1),
                (7, 2),
                (6, 3),
                (5, 4),
                (4, 5),
                (3, 6),
                (2, 7),
                (1, 0)
            ]
        );
    }

    #[test]
    fn reach_tests_as_python() {
        assert!(brush_in_reach([150.0, 0.0, 0.0], 50.0, [0.0; 3], 100.0));
        assert!(!brush_in_reach([150.1, 0.0, 0.0], 50.0, [0.0; 3], 100.0));
    }

    #[test]
    fn faces_a_box_reaches() {
        let l = [0.0; 3];
        // Straight along +X: +X only.
        let f = faces_touched(&[([50.0, -5.0, -5.0], [60.0, 5.0, 5.0])], l, 100.0);
        assert_eq!(f, [true, false, false, false, false, false]);
        // Beyond the far plane: none.
        let f = faces_touched(&[([150.0, -5.0, -5.0], [160.0, 5.0, 5.0])], l, 100.0);
        assert_eq!(f, [false; 6]);
        // Around the light: all.
        let f = faces_touched(&[([-5.0; 3], [5.0; 3])], l, 100.0);
        assert_eq!(f, [true; 6]);
        // Below and to +Z: -Y and +Z (the diagonal).
        let f = faces_touched(&[([-1.0, -51.0, 49.0], [1.0, -49.0, 51.0])], l, 100.0);
        assert_eq!(f, [false, false, false, true, true, false]);
    }

    #[test]
    fn face_matrices_put_the_axis_at_the_centre() {
        for face in 0..6 {
            let m = face_view_proj([10.0, 20.0, 30.0], 500.0, face);
            let axis = [
                [1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
            ][face];
            let p = [
                10.0 + 100.0 * axis[0],
                20.0 + 100.0 * axis[1],
                30.0 + 100.0 * axis[2],
                1.0f32,
            ];
            let clip: Vec<f32> = (0..4)
                .map(|r| (0..4).map(|c| m[c * 4 + r] * p[c]).sum())
                .collect();
            assert!(
                clip[0].abs() < 1e-3 && clip[1].abs() < 1e-3,
                "face {face}: {clip:?}"
            );
            let z = clip[2] / clip[3];
            assert!(z > 0.0 && z < 1.0, "face {face}: depth {z}");
        }
        // +X face: the GL cube's t runs along -y, so world +y is clip -y
        // here after the flip (row 0 at the top is GL's row 0 at -y).
        let m = face_view_proj([0.0; 3], 500.0, 0);
        let p = [100.0, 50.0, 0.0, 1.0f32];
        let y: f32 = (0..4).map(|c| m[c * 4 + 1] * p[c]).sum();
        assert!(y > 0.0);
    }

    #[test]
    fn pool_keeps_unchanged_casters_and_redraws_only_touched_faces() {
        let a = Arc::new(Caster {
            center: [50.0, 0.0, 0.0],
            reach: 5.0,
            lo: [45.0, -5.0, -5.0],
            hi: [55.0, 5.0, 5.0],
            tris: box_tris([50.0, 0.0, 0.0], [5.0; 3]),
            picture: Vec::new(),
        });
        let b = Arc::new(Caster {
            center: [0.0, -50.0, 0.0],
            reach: 5.0,
            lo: [-5.0, -55.0, -5.0],
            hi: [5.0, -45.0, 5.0],
            tris: box_tris([0.0, -50.0, 0.0], [5.0; 3]),
            picture: Vec::new(),
        });
        let mut pool = CasterPool::default();
        pool.sync_brushes([(0, &a), (1, &b)].into_iter());
        // Two boxes appended: their 72 vertices, one merged range.
        assert_eq!(pool.solids.take_uploads(), Some(vec![0..72]));
        let l = light(7, 0.0);
        let keys = pool.in_reach([0.0; 3], 100.0);
        assert_eq!(keys, vec![0, 1]);
        let drawn = Drawn::of(&pool, &l, 1024, &keys);
        // Nothing changed: nothing to draw, nothing to upload.
        let v = pool.changes.version();
        pool.sync_brushes([(0, &a), (1, &b)].into_iter());
        assert_eq!(pool.changes.version(), v);
        assert_eq!(pool.solids.take_uploads(), None);
        assert_eq!(
            drawn.faces_to(&Drawn::of(&pool, &l, 1024, &keys), &l),
            [false; 6]
        );
        // The box below moves: -Y only, and its span is rewritten in place.
        let b2 = Arc::new(Caster {
            center: [0.0, -60.0, 0.0],
            reach: 5.0,
            lo: [-5.0, -65.0, -5.0],
            hi: [5.0, -55.0, 5.0],
            tris: box_tris([0.0, -60.0, 0.0], [5.0; 3]),
            picture: Vec::new(),
        });
        pool.sync_brushes([(0, &a), (1, &b2)].into_iter());
        assert_eq!(pool.solids.take_uploads(), Some(vec![36..72]));
        let next = Drawn::of(&pool, &l, 1024, &pool.in_reach([0.0; 3], 100.0));
        assert_eq!(
            drawn.faces_to(&next, &l),
            [false, false, false, true, false, false]
        );
        assert_eq!(pool.entries.len(), 2);
        assert_eq!(pool.runs(&[0, 1], false), vec![0..72]);
    }

    /// One whose picture is found to have holes goes over to those that throw
    /// their picture's shadow, and only its lights' faces are drawn again.
    /// A Spotlight at `at` shining along `way`, `angle` degrees across.
    fn spot(at: [f32; 3], radius: f32, way: [f32; 3], angle: f32) -> ShadowLight {
        let long = way.iter().map(|v| v * v).sum::<f32>().sqrt();
        let mut row = [0.0f32; 16];
        row[..3].copy_from_slice(&at);
        row[3] = 1.0;
        row[7] = radius;
        row[11] = ((angle / 2.0).to_radians().cos() + 2.0) / 4.0;
        for k in 0..3 {
            row[12 + k] = way[k] / long;
        }
        let cone = crate::lightgrid::spot_cone(&row);
        assert!(cone.is_some());
        ShadowLight {
            pos: at,
            radius,
            cone,
            ..light(7, 0.0)
        }
    }

    /// Whatever a Spotlight lights looks its shadow up within the part of
    /// its map that is kept, its filter's taps too; what is beside its cone
    /// is not held, and a narrow one keeps little of a face.
    #[test]
    fn a_spotlights_map_is_kept_where_its_cone_reads_it() {
        let mut seed = 5u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let ways = [
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.3, -0.6, 0.7],
            [-1.0, -1.0, -1.0],
            [0.02, 0.01, -1.0],
            [1.0, 1.0, 0.0],
        ];
        for way in ways {
            for (angle, size) in [(14.0, 3072), (46.0, 1024), (90.0, 512), (150.0, 256)] {
                let l = spot([40.0, 300.0, -70.0], 2000.0, way, angle);
                let rects = l.lit_rects(size).expect("a cone");
                let long = way.iter().map(|v| v * v).sum::<f32>().sqrt();
                let edge = (angle / 2.0).to_radians().cos();
                let mut read = [0; 6];
                for _ in 0..4000 {
                    // A point the lamp lights (`spot_lit` above zero) ...
                    let wide = (angle / 2.0).to_radians().tan().min(4.0) * 1.1;
                    let d = [0, 1, 2].map(|k| way[k] / long + (rnd() * 2.0 - 1.0) * wide);
                    let far = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    let cos = (0..3).map(|k| d[k] * way[k] / long).sum::<f32>() / far;
                    if cos <= edge || far < 1e-3 {
                        continue;
                    }
                    // ... and where a tap of its filter may fall: beside it by
                    // as much as Classic's furthest, a texel's width at one
                    // unit times the softness, on the corners of a cube.
                    let off = 2.0 / size as f32 * SOFTNESS_DEFAULT * far;
                    let tap = [0, 1, 2].map(|k| d[k] + off * (rnd() * 2.0 - 1.0));
                    let p = [0, 1, 2].map(|k| l.pos[k] + tap[k] * (800.0 / far));
                    assert!(l.lights(p, p, size), "{way:?} {angle}: {p:?} not held");
                    // The face it is read from, and where on it.
                    let on = (0..6).find_map(|face| {
                        let m = face_view_proj(l.pos, l.far(), face);
                        let clip =
                            |r: usize| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
                        let w = clip(3);
                        let (u, v) = (clip(0) / w, clip(1) / w);
                        (w > 0.0 && u.abs() <= 1.0 && v.abs() <= 1.0).then_some((face, u, v))
                    });
                    let (face, u, v) = on.expect("a face");
                    let n = size as f32;
                    let (x, y) = ((u * 0.5 + 0.5) * n, (0.5 - v * 0.5) * n);
                    let r = rects[face]
                        .unwrap_or_else(|| panic!("{way:?} {angle}: face {face} not kept"));
                    let kept = x >= r[0] as f32
                        && x <= r[2] as f32
                        && y >= r[1] as f32
                        && y <= r[3] as f32;
                    assert!(
                        kept,
                        "{way:?} {angle}: ({x}, {y}) of face {face} outside {r:?}"
                    );
                    read[face] += 1;
                }
                // A face kept is one that is read, or beside one that is.
                let kept = rects.iter().filter(|r| r.is_some()).count();
                assert!(read.iter().sum::<i32>() > 300, "{way:?} {angle}");
                let area: u64 = rects
                    .iter()
                    .flatten()
                    .map(|r| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1]))
                    .sum();
                let face = u64::from(size) * u64::from(size);
                if angle == 14.0 {
                    assert!(
                        kept <= 3 && area * 8 < face,
                        "{way:?}: {kept} faces, {area} of {face}"
                    );
                }
                if angle == 46.0 {
                    assert!(area < face * 2, "{way:?}: {area} of {face}");
                }
            }
        }
        // What is beside the cone is not held; a lamp that is no Spotlight
        // holds all in its reach, and keeps every face whole.
        let down = spot([0.0, 500.0, 0.0], 2000.0, [0.0, -1.0, 0.0], 30.0);
        assert!(down.lights([-20.0, 0.0, -20.0], [20.0, 40.0, 20.0], 1024));
        assert!(!down.lights([600.0, 0.0, 0.0], [640.0, 40.0, 40.0], 1024));
        assert!(!down.lights([-20.0, 700.0, -20.0], [20.0, 740.0, 20.0], 1024));
        let rects = down.lit_rects(1024).unwrap();
        assert!(rects[3].is_some() && rects[2].is_none(), "{rects:?}");
        let lamp = light(1, 0.0);
        assert!(lamp.lights([600.0, 0.0, 0.0], [640.0, 40.0, 40.0], 1024));
        assert_eq!(lamp.lit_rects(1024), None);
        // The map is another's when the cone turns.
        let turned = spot([0.0, 500.0, 0.0], 2000.0, [0.1, -1.0, 0.0], 30.0);
        assert_ne!(light_key(&down), light_key(&turned));
    }

    /// A picture seen by more eyes than one has one set of lamps, the nearest
    /// to any of them, and keeps it while no eye goes far: no view of it
    /// takes another's maps.
    #[test]
    fn one_set_of_lamps_for_all_the_eyes_of_a_picture() {
        // Twenty lamps in a row, 100 apart, and twenty more far off.
        let near = (0..20).map(|k| light(k, 100.0 * k as f32));
        let far = (20..40).map(|k| light(k, 5000.0 + 100.0 * (k - 20) as f32));
        let lights: Vec<_> = near.chain(far).collect();
        let keys = |l: &[ShadowLight]| {
            let mut k: Vec<u32> = l.iter().map(|l| l.key).collect();
            k.sort_unstable();
            k
        };
        let (player, portal) = ([0.0; 3], [5440.0, 0.0, 0.0]);
        // Each alone: its own eight.
        assert_eq!(
            keys(&pick_by(&lights, &[player], 8)),
            (0..8).collect::<Vec<_>>()
        );
        assert_eq!(
            keys(&pick_by(&lights, &[portal], 8)),
            (21..29).collect::<Vec<_>>()
        );
        // Together: the nearest to either, and the same whichever is named first.
        let both = keys(&pick_by(&lights, &[player, portal], 8));
        assert_eq!(both, [0, 1, 2, 22, 23, 24, 25, 26]);
        assert_eq!(both, keys(&pick_by(&lights, &[portal, player], 8)));
        assert_eq!(
            keys(&pick(&lights, player, 8)),
            keys(&pick_by(&lights, &[player], 8))
        );
        // Kept while the eyes stand or go a little; looked for again when one
        // has gone far, or when there are more or fewer of them.
        let mut held = Picked::default();
        held.update_by(&lights, 1, &[player, portal]);
        assert_eq!((keys(&held.lights), held.looked), (both.clone(), 40));
        held.update_by(&lights, 1, &[[3.0, 0.0, 0.0], [5442.0, 1.0, 0.0]]);
        assert_eq!((keys(&held.lights), held.looked), (both.clone(), 0));
        held.update_by(&lights, 1, &[[3.0, 0.0, 0.0], [5700.0, 0.0, 0.0]]);
        assert_eq!(held.looked, 40);
        assert_eq!(keys(&held.lights), [0, 1, 2, 25, 26, 27, 28, 29]);
        held.update_by(&lights, 1, &[[3.0, 0.0, 0.0]]);
        assert_eq!((keys(&held.lights), held.looked), ((0..8).collect(), 40));
    }

    #[test]
    fn a_caster_with_holes_is_kept_apart() {
        let (a, b) = (boxed([50.0, 0.0, 0.0], 5.0), boxed([0.0, -50.0, 0.0], 5.0));
        let mut pool = CasterPool::default();
        pool.sync_brushes([(0, &a), (1, &b)].into_iter());
        pool.solids.take_uploads();
        assert_eq!(pool.pictures.take_uploads(), None);
        let l = light(7, 0.0);
        let mut drawn = Drawn::now(&pool, &l, 1024);
        let seen = pool.changes.version();
        // The box below, seen by its top alone.
        let mut cut = Arc::clone(&b);
        let top = b.tris.iter().filter(|p| p[1] > -50.0).take(3);
        Arc::make_mut(&mut cut).picture = top
            .map(|&pos| PictureCorner {
                pos,
                uv: [0.0; 2],
                tex: 9,
            })
            .collect();
        pool.sync_brush(1, Some(&cut));
        assert_eq!(pool.runs(&[0, 1], false), vec![0..36]);
        assert_eq!(pool.runs(&[0, 1], true), vec![0..3]);
        assert_eq!(pool.pictures.data, cut.picture);
        assert!(pool.solids.data[36..] == [[0.0; 3]; 36]);
        assert_eq!(pool.solids.take_uploads(), Some(vec![36..72]));
        assert_eq!(pool.pictures.take_uploads(), Some(vec![0..3]));
        let faces = drawn.follow(&pool, pool.changes.since(seen).unwrap(), &l);
        assert_eq!(faces, [false, false, false, true, false, false]);
        // Without holes, back it goes.
        pool.sync_brush(1, Some(&b));
        assert!(pool.runs(&[0, 1], true).is_empty());
        pool.sync_brush(0, None);
        assert_eq!(pool.pictures.data, [PictureCorner::default(); 3]);
    }

    /// While no light casts shadows the pool does not follow the scene: the
    /// caster it placed may be gone, and the one there is now have been made
    /// where that one was in memory. It is another all the same.
    #[test]
    fn a_caster_made_where_a_dropped_one_was_is_another() {
        let at = |x: f64| {
            let tris = box_tris([x, 0.0, 0.0], [5.0; 3]);
            let (lo, hi) = bounds(&tris);
            Arc::new(Caster {
                center: [x, 0.0, 0.0],
                reach: 5.0,
                lo,
                hi,
                tris,
                picture: Vec::new(),
            })
        };
        let mut pool = CasterPool::default();
        for step in 0..50 {
            let caster = at(f64::from(step));
            pool.sync_brushes([(0, &caster)].into_iter());
            assert_eq!(pool.entries[&0].center[0], f64::from(step));
            // (`caster` goes here, and the next takes its memory.)
        }
    }

    /// A caster at a place of its own making.
    fn boxed(at: [f64; 3], half: f64) -> Arc<Caster> {
        let tris = box_tris(at, [half; 3]);
        let (lo, hi) = bounds(&tris);
        Arc::new(Caster {
            center: at,
            reach: half,
            lo,
            hi,
            tris,
            picture: Vec::new(),
        })
    }

    /// Casters that come, go and move at random, a light among them: the
    /// cells give what looking at every caster gives, and a map that follows
    /// the changes holds and draws what one found afresh would.
    #[test]
    fn following_the_changes_is_finding_everything_afresh() {
        let mut seed = 7u64;
        let mut roll = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let place = |roll: &mut dyn FnMut(u64) -> u64| {
            let at = [0; 3].map(|_| roll(6000) as f64 - 3000.0);
            let half = [4.0, 60.0, 700.0, 3000.0][roll(4) as usize];
            (at, half)
        };
        let mut brushes = CasterPool::default();
        let lights = [150.0, 900.0, 40000.0].map(|radius| ShadowLight {
            pos: [100.0, -40.0, 900.0],
            radius,
            ..light(1, 0.0)
        });
        let mut drawn = lights.map(|l| Drawn::now(&brushes, &l, 256));
        let mut seen = 0;
        for step in 0..600 {
            for _ in 0..roll(4) {
                let (at, half) = place(&mut roll);
                let slot = roll(300) as u32;
                let there = roll(4) > 0;
                brushes.sync_brush(slot, there.then(|| boxed(at, half)).as_ref());
            }
            brushes.tidy();
            for (l, held) in lights.iter().zip(&mut drawn) {
                let was = held.clone();
                let faces = held.follow(&brushes, brushes.changes.since(seen).unwrap(), l);
                let now = Drawn::now(&brushes, l, 256);
                assert_eq!(*held, now, "step {step}");
                // (One that came and went between two looks touches nothing.)
                assert_eq!(faces, was.faces_to(&now, l), "step {step}");
                let all = |p: &CasterPool| {
                    let near = |e: &Entry| e.in_reach(l.pos.map(f64::from), l.far() as f64);
                    let mut keys: Vec<_> = p
                        .entries
                        .iter()
                        .filter(|(_, e)| near(e))
                        .map(|(k, _)| *k)
                        .collect();
                    keys.sort_unstable();
                    keys
                };
                let keys: Vec<_> = now.casters.iter().map(|c| c.0).collect();
                assert_eq!(keys, all(&brushes), "step {step}");
            }
            seen = brushes.changes.version();
        }
    }

    /// Settings > Advanced > Shadowed lights: the nearest so many, never
    /// none, and whether a view may still pick its own.
    #[test]
    fn fewer_lamps_are_the_nearest_ones() {
        let lamp = |key: u32| ShadowLight {
            key,
            packed: Some(key as usize),
            pos: [100.0 * key as f32, 0.0, 0.0],
            radius: 256.0,
            filter: [0.0; 3],
            plane: ALL_OF_IT,
            cone: None,
            follows: false,
        };
        let lamps: Vec<_> = (0..12).map(lamp).collect();
        let mut p = Picked::default();
        let keys = |p: &mut Picked, budget: usize| {
            p.set_budget(budget);
            p.update(&lamps, 1, [1100.0, 0.0, 0.0]);
            p.lights.iter().map(|l| l.key).collect::<Vec<_>>()
        };
        assert_eq!(keys(&mut p, 2), [11, 10]);
        assert!(p.held_back());
        assert_eq!(keys(&mut p, 0), [11], "one at least");
        assert_eq!(keys(&mut p, 99).len(), MAX_SHADOW_LIGHTS);
        assert!(!p.held_back());
    }

    /// The lamps in the picture have the maps, however near the ones behind
    /// the player are; what they leave goes to the nearest of the rest.
    #[test]
    fn lamps_in_the_frame_go_first() {
        let at = |k: u32, x: f32, z: f32| ShadowLight {
            pos: [x, 0.0, z],
            radius: 100.0,
            ..light(k, 0.0)
        };
        // Looking along -Z: 1 and 2 behind, 3 to 5 before the eye.
        let lamps = [
            at(1, 0.0, 200.0),
            at(2, 20.0, 250.0),
            at(3, 0.0, -900.0),
            at(4, 50.0, -600.0),
            at(5, -50.0, -1200.0),
        ];
        // (90 degrees up and across; `way` -1: about face.)
        let look = |way: f32| {
            let (near, far) = (0.1, 4096.0);
            let z = way * far / (near - far);
            let m = [
                [way, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, z, -way],
                [0.0, 0.0, near * far / (near - far), 0.0],
            ];
            let m: [f32; 16] = std::array::from_fn(|i| m[i / 4][i % 4]);
            (crate::in_view::Seen::new(&m, [0.0; 3], far), m)
        };
        let mut p = Picked::default();
        p.set_budget(2);
        let mut keys = |lamps: &[ShadowLight], way: f32| {
            let (frame, m) = look(way);
            p.update_in(lamps, 1, [0.0; 3], (&frame, &m));
            (p.lights.iter().map(|l| l.key).collect::<Vec<_>>(), p.looked)
        };
        assert_eq!(keys(&lamps, 1.0), (vec![4, 3], 5));
        assert_eq!(
            keys(&lamps, 1.0),
            (vec![4, 3], 0),
            "a still frame looks at none"
        );
        assert_eq!(keys(&lamps, -1.0), (vec![1, 2], 5));
        // One in the frame: the nearest of the others has the second.
        assert_eq!(keys(&lamps[..3], 1.0).0, [3, 1]);
        assert_eq!(keys(&lamps[..2], 1.0).0, [1, 2], "all there are");
    }

    /// The lights kept while the camera goes about are those a fresh look
    /// picks, and most steps look at none.
    #[test]
    fn the_picked_lights_stand_until_another_can_be_nearer() {
        let lights: Vec<_> = (0..200)
            .map(|k| ShadowLight {
                pos: [
                    (k * 37 % 200) as f32 * 40.0,
                    0.0,
                    (k * 91 % 200) as f32 * 40.0,
                ],
                ..light(k, 0.0)
            })
            .collect();
        let (mut held, mut looks) = (Picked::default(), 0);
        for step in 0..2000 {
            let camera = [f64::from(step) * 3.0, 50.0, 4000.0 - f64::from(step)];
            held.update(&lights, 1, camera);
            looks += usize::from(held.looked > 0);
            let set = |v: &[ShadowLight]| {
                let mut keys: Vec<u32> = v.iter().map(|l| l.key).collect();
                keys.sort_unstable();
                keys
            };
            assert_eq!(
                set(&held.lights),
                set(&pick(&lights, camera, MAX_SHADOW_LIGHTS)),
                "step {step}"
            );
        }
        assert!(looks < 1000, "{looks} looks in 2000 steps");
        held.update(&lights, 1, [6000.0 - 3.0, 50.0, 2001.0]);
        assert_eq!(held.looked, 0, "still");
        held.update(&lights, 2, [6000.0 - 3.0, 50.0, 2001.0]);
        assert_eq!(held.looked, 200, "the lights changed");
    }

    #[test]
    fn a_box_shows_in_the_part_of_the_face_it_is_seen_in() {
        let (l, far, size) = ([0.0f32; 3], 1000.0, 1024);
        // Ten units wide, 100 along +X: its near corners are 5 in 95 from the
        // middle, 27 texels of the 512 to the edge, and 2 more.
        let b = ([95.0, -5.0, -5.0], [105.0, 5.0, 5.0]);
        assert_eq!(face_rect(&b, l, far, 0, size), Some([483, 483, 541, 541]));
        // Behind the face that looks the other way, and out of the face's
        // sight when it stands off to the side.
        assert_eq!(face_rect(&b, l, far, 1, size), None);
        let aside = ([95.0, -5.0, 300.0], [105.0, 5.0, 310.0]);
        assert_eq!(face_rect(&aside, l, far, 0, size), None);
        // One that the light is in, or beside: all of the face.
        let about = ([-5.0, -5.0, -5.0], [50.0, 5.0, 5.0]);
        assert_eq!(face_rect(&about, l, far, 0, size), Some([0, 0, size, size]));
        // Up the map is down the face: one above the middle is in its top half.
        let above = ([95.0, 40.0, -5.0], [105.0, 50.0, 5.0]);
        let [x0, y0, x1, y1] = face_rect(&above, l, far, 0, size).unwrap();
        assert!(
            x0 < 512 && x1 > 512 && (y1 < 512 || y0 > 512),
            "{:?}",
            [x0, y0, x1, y1]
        );
    }

    #[test]
    fn a_face_is_near_an_eye_its_light_can_reach() {
        let (l, far) = ([0.0f32; 3], 1000.0);
        let near = |eye, reach| {
            (0..6)
                .filter(|&f| face_near(l, far, f, eye, reach))
                .collect::<Vec<_>>()
        };
        // Along +X, well inside its pyramid: that face alone.
        assert_eq!(near([500.0, 0.0, 0.0], 100.0), [0]);
        // Between +X and +Z: both; and all six round the light itself.
        assert_eq!(near([400.0, 0.0, 400.0], 50.0), [0, 4]);
        assert_eq!(near([10.0, 0.0, 0.0], 100.0), [0, 1, 2, 3, 4, 5]);
        // Past the light's reach and the eye's together: none.
        assert!(near([1200.0, 0.0, 0.0], 100.0).is_empty());
        assert_eq!(near([1050.0, 0.0, 0.0], 100.0), [0]);
    }
}
