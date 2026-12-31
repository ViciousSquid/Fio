//! The effect passes' data: FIRE/ORB/CUSTOM animations, explosions, particle
//! emitters, heat haze, scorch marks, physically textured blood decals, lights
//! and the view's shake.
//!
//! Python references: `renderer/forward/passes.py::draw_effects_instanced`
//! and what it calls (Advanced's `hd_high/passes.py` is the same), the
//! Effect columns of `engine/entity_table.py` (ported as
//! `fio_sim::effect_render`), `renderer/core/resources.py::_load_fire_gif`
//! (the animations), `engine/decal_table.py` (the scorch rows: `box_matrix`,
//! `box_inverse`, `DecalTable.frame`'s fade) and `engine/shake.py::apply`
//! ([`shaken`]).
//!
//! Each step is redone only when what it is made from changes: the Effect
//! rows when the things journal names an Effect (or things come or go) or
//! the store's generation moves; the instance rows when those rows, the
//! drawn set or the eye's place moved (and, while an animation or a burst
//! plays, its clock); the scorch rows when one is made or while one fades;
//! the lights when one of them changes. A frame with no Effect costs a few
//! compares.

use std::collections::HashMap;

use fio_sim::effect_render::{
    fire_frame, EffectTable, EXPLOSION_FLOATS, EXPLOSION_SHEET, FIRE_TEXTURES, HAZE_FLOATS,
    ORB_TEXTURES, PARTICLE_FLOATS,
};
use fio_sim::explosions::effects::FAMILY_EXPLOSION;
use fio_sim::session::PlaySession;
use fio_world::World;

/// One fire billboard: centre, size, and the frame (layer) of its
/// animation's texture array.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FireInstance {
    pub pos: [f32; 3],
    pub size: [f32; 2],
    pub frame: u32,
}

/// One projected decal (`DecalTable.frame`'s row): the box's column-major
/// model matrix, its inverse, and `(variant, opacity, kind, flags)`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DecalInstance {
    pub model: [f32; 16],
    pub inverse: [f32; 16],
    pub params: [f32; 4],
}

/// A decoded image (RGBA8, top row first).
#[derive(Clone, Debug)]
pub struct Image {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

/// The authored blood material texture array. Layers 0..7 are wall
/// variants and 8..13 are floor variants; the maps share one resolution.
#[derive(Clone, Debug)]
pub struct BloodImages {
    pub size: (u32, u32),
    pub albedo: Vec<Vec<u8>>,
    pub normal: Vec<Vec<u8>>,
    pub material: Vec<Vec<u8>>,
}

/// A decoded animation (`_load_fire_gif`): every frame composited, and when
/// each ends (`float32` seconds, cumulative).
#[derive(Clone, Debug)]
pub struct Anim {
    pub size: (u32, u32),
    pub frames: Vec<Vec<u8>>,
    pub cumulative: Vec<f32>,
    pub held: std::sync::Arc<fio_sim::pictures::Held>,
}

/// `logic_combat.BLOOD_LIFETIME`, `BLOOD_FADE_TIME`: a scorch fades as blood
/// does (the same decal table).
pub const DECAL_LIFETIME: f64 = 90.0;
pub const DECAL_FADE: f64 = 20.0;
/// `decal_table.CAPACITY`: the most decals alive at once.
pub const DECAL_CAPACITY: usize = 512;
/// `decal_table.IMAGE`.
pub const DECAL_IMAGE: f32 = 2.0;
/// The scorch image (`explosions.SCORCH_IMAGE`, in `assets/textures/decals`).
pub const SCORCH_PATH: &str = "assets/textures/decals/scorch_01.png";

/// Load the authored wall/floor blood albedo, tangent normal and packed
/// roughness/metal maps as matching texture-array layers.
fn decode_blood_images(textures: &mut crate::textures::Textures) -> Option<BloodImages> {
    let mut size = None;
    let mut albedo = Vec::with_capacity(14);
    let mut normal = Vec::with_capacity(14);
    let mut material = Vec::with_capacity(14);
    for (kind, count) in [("wall", 8usize), ("floor", 6usize)] {
        for variant in 1..=count {
            let stem = format!("assets/textures/decals/blood_{kind}_{variant:02}");
            let mut load = |suffix: &str| -> Option<Image> {
                let bytes = textures.asset_bytes(&format!("{stem}{suffix}"))?;
                decode_image(&bytes)
            };
            let a = load(".png")?;
            let n = load("_n.webp")?;
            let m = load("_m.webp")?;
            if a.size != n.size || a.size != m.size || size.is_some_and(|s| s != a.size) {
                return None;
            }
            size = Some(a.size);
            albedo.push(a.rgba);
            normal.push(n.rgba);
            material.push(m.rgba);
        }
    }
    Some(BloodImages {
        size: size?,
        albedo,
        normal,
        material,
    })
}

/// What a fire's frames may take together.
const GIF_BYTES: usize = 256 << 20;

/// Decode a GIF as `_load_fire_gif` does: every frame composited (Pillow's
/// `ImageSequence`), its delay at least 0.01 s, the cumulative timings
/// summed in `float32`.
pub fn decode_gif(bytes: &[u8]) -> Option<Anim> {
    let mut frames = Vec::new();
    let mut cumulative = Vec::new();
    let mut size = (0, 0);
    let mut total = 0.0f32;
    for frame in fio_sim::pictures::gif_frames(bytes)? {
        let frame = frame.ok()?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = if den == 0 {
            100.0
        } else {
            num as f64 / den as f64
        };
        let seconds = (ms / 1000.0).max(0.01) as f32;
        total += seconds;
        cumulative.push(total);
        let buffer = frame.into_buffer();
        size = buffer.dimensions();
        frames.push(buffer.into_raw());
        // (All of them are held: one that is too long ends sooner.)
        if frames.len() * frames[0].len() > GIF_BYTES {
            break;
        }
    }
    if frames.is_empty() {
        return None;
    }
    let held = fio_sim::pictures::hold(frames.iter().map(Vec::len).sum())?.into();
    Some(Anim {
        size,
        frames,
        cumulative,
        held,
    })
}

/// Decode a still image (PNG, JPEG, WebP) as RGBA8.
pub fn decode_image(bytes: &[u8]) -> Option<Image> {
    let img = fio_sim::pictures::load(bytes).ok()?.to_rgba8();
    Some(Image {
        size: img.dimensions(),
        rgba: img.into_raw(),
    })
}

/// `decal_table.box_matrix(centre, forward, width, depth, roll, height)`:
/// the column-major matrix taking the unit cube to a decal box.
pub fn box_matrix(
    centre: [f64; 3],
    forward: [f64; 3],
    width: f64,
    depth: f64,
    roll: f64,
    height: Option<f64>,
) -> [f32; 16] {
    let [mut fx, mut fy, mut fz] = forward;
    let length = (fx * fx + fy * fy + fz * fz).sqrt().max(1e-9);
    fx /= length;
    fy /= length;
    fz /= length;
    let (mut rx, mut ry, mut rz) = if fy.abs() > 0.9 {
        (0.0, -fz, fy)
    } else {
        (fz, 0.0, -fx)
    };
    let length = (rx * rx + ry * ry + rz * rz).sqrt().max(1e-9);
    rx /= length;
    ry /= length;
    rz /= length;
    let (mut ux, mut uy, mut uz) = (fy * rz - fz * ry, fz * rx - fx * rz, fx * ry - fy * rx);
    if roll != 0.0 {
        let (c, s) = (roll.cos(), roll.sin());
        let r = (rx * c + ux * s, ry * c + uy * s, rz * c + uz * s);
        let u = (ux * c - rx * s, uy * c - ry * s, uz * c - rz * s);
        (rx, ry, rz) = r;
        (ux, uy, uz) = u;
    }
    let h = height.unwrap_or(width);
    let [cx, cy, cz] = centre;
    [
        rx * width,
        ry * width,
        rz * width,
        0.0,
        ux * h,
        uy * h,
        uz * h,
        0.0,
        fx * depth,
        fy * depth,
        fz * depth,
        0.0,
        cx,
        cy,
        cz,
        1.0,
    ]
    .map(|v| v as f32)
}

/// The box of a mark whose brush has moved so since
/// (`fio_sim::combat::LiesOn::carried`).
fn carried_box(m: [f32; 16], by: &fio_sim::combat::Carried) -> [f32; 16] {
    let (turn, from, to) = by;
    let mut out = m;
    for c in 0..4 {
        // (Its last column is where it is, the others are its sides.)
        let about = if c == 3 { *from } else { [0.0; 3] };
        let v: [f64; 3] = std::array::from_fn(|k| f64::from(m[c * 4 + k]) - about[k]);
        for k in 0..3 {
            let at = turn[k][0] * v[0] + turn[k][1] * v[1] + turn[k][2] * v[2];
            out[c * 4 + k] = (at + if c == 3 { to[k] } else { 0.0 }) as f32;
        }
    }
    out
}

/// `box_inverse(model)`: the inverse (in `float64`, stored `float32`), the
/// same column-major layout.
pub fn box_inverse(model: &[f32; 16]) -> [f32; 16] {
    let m: [f64; 16] = model.map(f64::from);
    let inv = invert4(&m).unwrap_or([0.0; 16]);
    inv.map(|v| v as f32)
}

/// A 4x4 inverse by cofactors (the layout is kept: the inverse of the
/// transpose is the transpose of the inverse).
fn invert4(m: &[f64; 16]) -> Option<[f64; 16]> {
    let mut inv = [0.0; 16];
    inv[0] = m[5] * m[10] * m[15] - m[5] * m[11] * m[14] - m[9] * m[6] * m[15]
        + m[9] * m[7] * m[14]
        + m[13] * m[6] * m[11]
        - m[13] * m[7] * m[10];
    inv[4] = -m[4] * m[10] * m[15] + m[4] * m[11] * m[14] + m[8] * m[6] * m[15]
        - m[8] * m[7] * m[14]
        - m[12] * m[6] * m[11]
        + m[12] * m[7] * m[10];
    inv[8] = m[4] * m[9] * m[15] - m[4] * m[11] * m[13] - m[8] * m[5] * m[15]
        + m[8] * m[7] * m[13]
        + m[12] * m[5] * m[11]
        - m[12] * m[7] * m[9];
    inv[12] = -m[4] * m[9] * m[14] + m[4] * m[10] * m[13] + m[8] * m[5] * m[14]
        - m[8] * m[6] * m[13]
        - m[12] * m[5] * m[10]
        + m[12] * m[6] * m[9];
    inv[1] = -m[1] * m[10] * m[15] + m[1] * m[11] * m[14] + m[9] * m[2] * m[15]
        - m[9] * m[3] * m[14]
        - m[13] * m[2] * m[11]
        + m[13] * m[3] * m[10];
    inv[5] = m[0] * m[10] * m[15] - m[0] * m[11] * m[14] - m[8] * m[2] * m[15]
        + m[8] * m[3] * m[14]
        + m[12] * m[2] * m[11]
        - m[12] * m[3] * m[10];
    inv[9] = -m[0] * m[9] * m[15] + m[0] * m[11] * m[13] + m[8] * m[1] * m[15]
        - m[8] * m[3] * m[13]
        - m[12] * m[1] * m[11]
        + m[12] * m[3] * m[9];
    inv[13] = m[0] * m[9] * m[14] - m[0] * m[10] * m[13] - m[8] * m[1] * m[14]
        + m[8] * m[2] * m[13]
        + m[12] * m[1] * m[10]
        - m[12] * m[2] * m[9];
    inv[2] = m[1] * m[6] * m[15] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15]
        + m[5] * m[3] * m[14]
        + m[13] * m[2] * m[7]
        - m[13] * m[3] * m[6];
    inv[6] = -m[0] * m[6] * m[15] + m[0] * m[7] * m[14] + m[4] * m[2] * m[15]
        - m[4] * m[3] * m[14]
        - m[12] * m[2] * m[7]
        + m[12] * m[3] * m[6];
    inv[10] = m[0] * m[5] * m[15] - m[0] * m[7] * m[13] - m[4] * m[1] * m[15]
        + m[4] * m[3] * m[13]
        + m[12] * m[1] * m[7]
        - m[12] * m[3] * m[5];
    inv[14] = -m[0] * m[5] * m[14] + m[0] * m[6] * m[13] + m[4] * m[1] * m[14]
        - m[4] * m[2] * m[13]
        - m[12] * m[1] * m[6]
        + m[12] * m[2] * m[5];
    inv[3] = -m[1] * m[6] * m[11] + m[1] * m[7] * m[10] + m[5] * m[2] * m[11]
        - m[5] * m[3] * m[10]
        - m[9] * m[2] * m[7]
        + m[9] * m[3] * m[6];
    inv[7] = m[0] * m[6] * m[11] - m[0] * m[7] * m[10] - m[4] * m[2] * m[11]
        + m[4] * m[3] * m[10]
        + m[8] * m[2] * m[7]
        - m[8] * m[3] * m[6];
    inv[11] = -m[0] * m[5] * m[11] + m[0] * m[7] * m[9] + m[4] * m[1] * m[11]
        - m[4] * m[3] * m[9]
        - m[8] * m[1] * m[7]
        + m[8] * m[3] * m[5];
    inv[15] = m[0] * m[5] * m[10] - m[0] * m[6] * m[9] - m[4] * m[1] * m[10]
        + m[4] * m[2] * m[9]
        + m[8] * m[1] * m[6]
        - m[8] * m[2] * m[5];
    let det = m[0] * inv[0] + m[1] * inv[4] + m[2] * inv[8] + m[3] * inv[12];
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    Some(inv.map(|v| v / det))
}

/// `ShakeRuntime.apply(view)`: the camera `(eye, forward, up)` whose view
/// is `shake * view`, the shake `T(across, up) Rz(roll) Rx(pitch) Ry(yaw)`
/// in camera space (degrees, world units).
pub fn shaken(
    eye: [f64; 3],
    forward: [f64; 3],
    up: [f64; 3],
    w: &fio_sim::explosions::Wobble,
) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
        v.map(|x| x / l)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let f = norm(forward);
    let s = norm(cross(f, up));
    let u = cross(s, f);
    let rows = [s, u, f.map(|x| -x)];
    let rot = |deg: f64, axis: usize| -> [[f64; 3]; 3] {
        let (sn, c) = deg.to_radians().sin_cos();
        match axis {
            0 => [[1.0, 0.0, 0.0], [0.0, c, -sn], [0.0, sn, c]],
            1 => [[c, 0.0, sn], [0.0, 1.0, 0.0], [-sn, 0.0, c]],
            _ => [[c, -sn, 0.0], [sn, c, 0.0], [0.0, 0.0, 1.0]],
        }
    };
    let mul = |a: [[f64; 3]; 3], b: [[f64; 3]; 3]| {
        let mut o = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                o[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
            }
        }
        o
    };
    let m = mul(mul(rot(w.roll, 2), rot(w.pitch, 0)), rot(w.yaw, 1));
    let row = |i: usize| -> [f64; 3] {
        [0, 1, 2].map(|k| m[i][0] * rows[0][k] + m[i][1] * rows[1][k] + m[i][2] * rows[2][k])
    };
    let (right, upr, back) = (row(0), row(1), row(2));
    let eye = [0, 1, 2].map(|k| eye[k] - w.across * right[k] - w.up * upr[k]);
    (eye, back.map(|x| -x), upr)
}

/// The effect passes' data for the 3D view.
#[derive(Default)]
pub struct Effects {
    pub table: EffectTable,
    /// Play (Some(true)), the editor, or not synced yet.
    play: Option<bool>,
    /// Thing slots the journal named since the last sync, and whether every
    /// Effect must be read again.
    changes: Vec<u32>,
    full: bool,
    /// Decoded animations by path (None: it did not decode), and the order
    /// they were decoded in (the pass uploads each once).
    anim_ids: HashMap<String, Option<usize>>,
    pub anims: Vec<Anim>,
    /// The EXPLOSION sheet, scorch image and blood PBR arrays, read on first need.
    pub sheet: Option<Image>,
    pub scorch_image: Option<Image>,
    pub blood_images: Option<BloodImages>,
    sheet_tried: bool,
    scorch_tried: bool,
    blood_tried: bool,
    pub fires: Vec<FireInstance>,
    /// `(animation, first instance, count)`: runs of one animation in the
    /// back-to-front order.
    pub fire_runs: Vec<(usize, u32, u32)>,
    pub explosions: Vec<[f32; EXPLOSION_FLOATS]>,
    pub particles: Vec<[f32; PARTICLE_FLOATS]>,
    pub hazes: Vec<[f32; HAZE_FLOATS]>,
    pub decals: Vec<DecalInstance>,
    /// Blood in the air: each drop's place and size, and how it moves.
    pub drops: Vec<[f32; 8]>,
    /// Bumped when the list beside it changes (what the pass uploads).
    pub fires_version: u64,
    pub explosions_version: u64,
    pub particles_version: u64,
    pub hazes_version: u64,
    /// The haze behind whoever flies, made before [`Effects::sync`].
    pub trails: crate::trails::Trails,
    pub decals_version: u64,
    pub drops_version: u64,
    /// The render clock wrapped for the shaders, and whether anything drawn
    /// moves with it (the view is then drawn every frame).
    pub time: f32,
    pub animating: bool,
    /// The Effects' lights: `(thing slot, light row)` in slot order, with a
    /// version; and the lamps Advanced's exposure counts (every Effect's
    /// authored light: `_env_lamps` reads all their rows, kept while their
    /// number and reach stand), with theirs.
    pub lights: Vec<(u32, [f32; 16])>,
    pub lights_version: u64,
    pub lamps: Vec<(f64, f64, [f64; 3])>,
    pub lamps_version: u64,
    lamps_key: Option<(usize, i64)>,
    /// What the instance rows were last made from.
    made: Option<(u64, u64, [i64; 2])>,
    /// What the decals were last made of, and between which times they stand
    /// as they are (one fading does not).
    scorch_seen: Option<(usize, u64, bool)>,
    /// How far the brushes with blood and with spit on them had moved.
    scorch_carried: [Vec<Option<fio_sim::combat::Carried>>; 2],
    scorch_stands: std::ops::Range<f64>,
    /// Explosions played from the Effect panel while editing.
    played: Option<fio_sim::explosions::effects::EffectStore>,
    /// When the editor's clock started (its Effects animate from it).
    editor_start: Option<std::time::Instant>,
}

/// How many who arrive at a time give light.
const ARRIVAL_LIGHTS: usize = 3;

/// How far from the eye a haze is drawn.
pub(crate) const HAZE_REACH: f64 = fio_sim::effect_render::HAZE_DISTANCE;

impl Effects {
    /// The things journal named `slots` (or, `None`, everything may have
    /// changed): read again at the next [`Effects::sync`].
    pub fn note_changes(&mut self, slots: Option<&[u32]>) {
        match slots {
            Some(s) => self.changes.extend_from_slice(s),
            None => self.full = true,
        }
    }

    /// What the next map begins with. The pass keeps the animations it has
    /// uploaded by their place in the list, so the list goes on (or a torch
    /// shows whatever stood in its place before), and so do the versions.
    pub fn next_map(self) -> Effects {
        Effects {
            anim_ids: (self.anim_ids.into_iter())
                .filter(|(_, id)| id.is_some())
                .collect(),
            anims: self.anims,
            fires_version: self.fires_version + 1,
            explosions_version: self.explosions_version + 1,
            particles_version: self.particles_version + 1,
            hazes_version: self.hazes_version + 1,
            decals_version: self.decals_version + 1,
            drops_version: self.drops_version + 1,
            lights_version: self.lights_version + 1,
            lamps_version: self.lamps_version + 1,
            ..Default::default()
        }
    }

    /// The editor's render clock: seconds since its first frame.
    pub fn editor_clock(&mut self) -> f64 {
        crate::clock::since(
            *self
                .editor_start
                .get_or_insert_with(std::time::Instant::now),
        )
    }

    /// Play `thing`'s explosion while editing (`preview_explosion`): drawn
    /// alone, and back to its type when it has played.
    pub fn explode(&mut self, world: &World, thing: fio_world::Handle) {
        let now = self.editor_clock();
        let Some(r) = world.things.row(thing) else {
            return;
        };
        let kind = fio_sim::explosions::effects::authored_type(&world.things.props[r]);
        let mut rng = fio_ai::rng::PyRandom::new(1);
        let store = self.played.get_or_insert_with(Default::default);
        store.trigger_explosion(world, thing, now, Some(&kind), &mut rng);
    }

    fn anim(
        &mut self,
        path: &str,
        textures: &mut Option<&mut crate::textures::Textures>,
    ) -> Option<usize> {
        if let Some(&id) = self.anim_ids.get(path) {
            return id;
        }
        let id = textures
            .as_mut()
            .and_then(|t| t.asset_bytes(path))
            .and_then(|b| decode_gif(&b))
            .map(|a| {
                self.anims.push(a);
                self.anims.len() - 1
            });
        self.anim_ids.insert(path.to_string(), id);
        id
    }

    /// The pictures of an arrival in the colour `tint`.
    fn arrival_anim(
        &mut self,
        tint: [u8; 3],
        textures: &mut Option<&mut crate::textures::Textures>,
    ) -> Option<usize> {
        let [r, g, b] = tint;
        let name = format!("{}#{r:02x}{g:02x}{b:02x}", crate::arrival::SHEET);
        if let Some(&id) = self.anim_ids.get(&name) {
            return id;
        }
        let bytes = textures
            .as_mut()
            .and_then(|t| t.asset_bytes(crate::arrival::SHEET));
        let id = bytes.and_then(|b| crate::arrival::anim(&b, tint)).map(|a| {
            self.anims.push(a);
            self.anims.len() - 1
        });
        self.anim_ids.insert(name, id);
        id
    }

    /// Bring everything up to date for a frame at `now` (the render clock:
    /// Play's, or the editor's), seen from `eye`.
    pub fn sync(
        &mut self,
        world: &World,
        session: Option<&PlaySession>,
        eye: [f64; 3],
        now: f64,
        mut textures: Option<&mut crate::textures::Textures>,
    ) {
        let play = session.is_some();
        if self.play != Some(play) {
            // Play's clock starts at its own origin; the editor's at 0.
            let origin = if play {
                fio_sim::session::CLOCK_START
            } else {
                0.0
            };
            self.table = EffectTable::new(origin);
            self.play = Some(play);
            self.full = true;
        }
        if let Some(p) = self.played.as_mut() {
            p.finish_explosions(world, now, &mut fio_ai::rng::PyRandom::new(1));
            if play || !p.has_returns() {
                self.played = None;
            }
        }
        let store = session
            .map(|s| &s.explosions.effects)
            .or(self.played.as_ref());
        let changes = std::mem::take(&mut self.changes);
        let changed = if std::mem::take(&mut self.full) {
            None
        } else {
            Some(&changes[..])
        };
        self.table.sync(world, store, changed);
        self.table.place(world, session.map(|s| &s.motion));
        let trails = !self.trails.rows.is_empty();
        if self.table.rows.is_empty()
            && self.lights.is_empty()
            && self.explosions.is_empty()
            && self.particles.is_empty()
            && self.fires.is_empty()
            && self.hazes.is_empty()
            && session.is_none_or(|s| s.gunfire.arrivals.is_empty())
        {
            self.sync_drops(session, now);
            self.animating = !self.drops.is_empty() || trails;
            if trails {
                self.time = self.table.shader_time(now);
            }
            self.sync_scorches(session, now, &mut textures);
            return;
        }
        // (Each list below goes over the Effects once.)
        fio_prof::tally::rows(self.table.rows.len());
        self.table.advance(now, play);
        self.time = self.table.shader_time(now);
        self.sync_lights(session, eye, now);

        let camera = Some((eye[0], eye[2]));
        let key = (
            self.table.version,
            self.table.alive_version,
            [eye[0].to_bits() as i64, eye[2].to_bits() as i64],
        );
        let any_alive = self.table.rows.iter().any(|r| r.alive && !r.hidden);
        // An emitter's rows follow the clock too (a burst is drawn for a
        // while after its explosion): looked at every frame while one is
        // there (a handful of rows; uploaded only when they differ).
        let bursting = self.table.rows.iter().any(|r| r.look.emitter != 0);
        if self.made != Some(key) || bursting {
            self.made = Some(key);
            fio_prof::tally::rows(3 * self.table.rows.len());
            let rows = self.table.explosion_rows(camera);
            if rows != self.explosions {
                self.explosions = rows;
                self.explosions_version += 1;
            }
            let rows = self.table.particle_rows(now, camera);
            if rows != self.particles {
                self.particles = rows;
                self.particles_version += 1;
            }
            let rows = self.table.haze_rows(camera);
            if rows != self.hazes {
                self.hazes = rows;
                self.hazes_version += 1;
            }
        }
        if !self.explosions.is_empty() && !self.sheet_tried {
            self.sheet_tried = true;
            self.sheet = textures
                .as_mut()
                .and_then(|t| t.asset_bytes(EXPLOSION_SHEET))
                .and_then(|b| decode_image(&b));
        }
        let come = self.sync_fires(session, eye, now, &mut textures);
        self.sync_scorches(session, now, &mut textures);
        self.sync_drops(session, now);
        self.animating = any_alive
            || self.played.is_some()
            || !self.particles.is_empty()
            || !self.drops.is_empty()
            || come
            || trails;
    }

    /// The fire billboards (`draw_fire_effects_instanced`): every live
    /// FIRE, ORB and CUSTOM, its animation's frame at `now`, back to front.
    /// Whether anybody is just arriving (`arrival.rs`).
    fn sync_fires(
        &mut self,
        session: Option<&PlaySession>,
        eye: [f64; 3],
        now: f64,
        textures: &mut Option<&mut crate::textures::Textures>,
    ) -> bool {
        let mut drawn: Vec<(f64, usize, FireInstance)> = Vec::new();
        fio_prof::tally::rows(self.table.rows.len());
        for i in 0..self.table.rows.len() {
            let r = &self.table.rows[i];
            if !r.alive
                || r.hidden
                || r.family == FAMILY_EXPLOSION
                || r.family == fio_sim::explosions::effects::FAMILY_PARTICLES
            {
                continue;
            }
            let (path, looping) = match r.family {
                0 => (FIRE_TEXTURES[r.look.variant as usize % 5].to_string(), true),
                2 => (ORB_TEXTURES[r.look.variant as usize % 5].to_string(), true),
                _ => match &r.look.custom_gif {
                    Some(p) if !p.trim().is_empty() => {
                        (p.trim().replace('\\', "/"), r.look.custom_loop)
                    }
                    _ => continue,
                },
            };
            let (elapsed, phase, pos, size, family) = (
                py_max0(now - r.spawn) as f32,
                r.phase,
                r.pos,
                r.look.size,
                r.family,
            );
            let mut anim = self.anim(&path, textures);
            if anim.is_none() && matches!(family, 0 | 2) {
                // An absent variant falls back to 01.
                let first = if family == 0 {
                    FIRE_TEXTURES[0]
                } else {
                    ORB_TEXTURES[0]
                };
                anim = self.anim(first, textures);
            }
            let Some(a) = anim else { continue };
            let frame = fire_frame(elapsed, phase, &self.anims[a].cumulative, looping) as u32;
            let (dx, dz) = (pos[0] as f64 - eye[0], pos[2] as f64 - eye[2]);
            drawn.push((-(dx * dx + dz * dz), a, FireInstance { pos, size, frame }));
        }
        let mut come = false;
        let arrivals = session.map_or(&[][..], |s| &s.gunfire.arrivals[..]);
        for a in arrivals {
            let mut pieces = Vec::new();
            crate::arrival::pieces(a, now, eye, &mut pieces);
            if pieces.is_empty() {
                continue;
            }
            come = true;
            let Some(id) = self.arrival_anim(a.tint, textures) else {
                continue;
            };
            let (dx, dz) = (a.at[0] - eye[0], a.at[2] - eye[2]);
            let far = -(dx * dx + dz * dz);
            drawn.extend(pieces.into_iter().map(|p| (far, id, p)));
        }
        drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
        let fires: Vec<FireInstance> = drawn.iter().map(|d| d.2).collect();
        let mut runs: Vec<(usize, u32, u32)> = Vec::new();
        for (i, d) in drawn.iter().enumerate() {
            match runs.last_mut() {
                Some(run) if run.0 == d.1 => run.2 += 1,
                _ => runs.push((d.1, i as u32, 1)),
            }
        }
        if fires != self.fires || runs != self.fire_runs {
            self.fires = fires;
            self.fire_runs = runs;
            self.fires_version += 1;
        }
        come
    }

    /// The Effects' lights (the entity table's Effect light rows), and the
    /// lamps Advanced's exposure counts.
    fn sync_lights(&mut self, session: Option<&PlaySession>, eye: [f64; 3], now: f64) {
        fio_prof::tally::rows(2 * self.table.rows.len());
        let mut lights: Vec<(u32, [f32; 16])> = self
            .table
            .rows
            .iter()
            .filter_map(|r| r.light_row().map(|l| (r.thing.slot, l)))
            .collect();
        lights.sort_by_key(|l| l.0);
        // Whoever arrives lights up what is near them: of many the nearest.
        let arrivals = session.map_or(&[][..], |s| &s.gunfire.arrivals[..]);
        let mut near: Vec<(f64, [f32; 16])> = arrivals
            .iter()
            .filter_map(|a| {
                let far = |k: usize| (a.at[k] - eye[k]).powi(2);
                Some((far(0) + far(1) + far(2), crate::arrival::light(a, now)?))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rows = near.iter().take(ARRIVAL_LIGHTS).enumerate();
        lights.extend(rows.map(|(n, l)| (u32::MAX - ARRIVAL_LIGHTS as u32 + n as u32, l.1)));
        if lights != self.lights {
            self.lights = lights;
            self.lights_version += 1;
        }
        // `_env_lamps`: kept while the number of lamps and their reach
        // (rounded to a tenth) stand.
        let radius: f64 = self
            .table
            .rows
            .iter()
            .map(|r| r.look.params[3] as f64)
            .sum();
        let key = (self.table.rows.len(), (radius * 10.0).round() as i64);
        if self.lamps_key != Some(key) {
            self.lamps_key = Some(key);
            self.lamps = self
                .table
                .rows
                .iter()
                .map(|r| {
                    let c = r.look.light_colour.map(|v| (v.max(0.0) as f64).powf(2.2));
                    (r.light_intensity as f64, r.look.params[3] as f64, c)
                })
                .collect();
            self.lamps_version += 1;
        }
    }

    /// The drops of blood in the air at `now` (`BloodSpurt::drop_at`).
    fn sync_drops(&mut self, session: Option<&PlaySession>, now: f64) {
        let spurts = session.map_or(&[][..], |s| &s.gunfire.spurts[..]);
        if spurts.is_empty() && self.drops.is_empty() {
            return;
        }
        let had = !self.drops.is_empty();
        self.drops.clear();
        for s in spurts {
            for k in 0..s.drops {
                if let Some((p, v, size)) = s.drop_at(k, now) {
                    let [p, v] = [p, v].map(|a| a.map(|c| c as f32));
                    self.drops
                        .push([p[0], p[1], p[2], size as f32, v[0], v[1], v[2], 0.0]);
                }
            }
        }
        if had || !self.drops.is_empty() {
            self.drops_version += 1;
        }
    }

    /// Merge scorch and blood marks into one age-ordered projected-decal
    /// stream. Blood maps are decoded once and shared by both renderers.
    fn sync_scorches(
        &mut self,
        session: Option<&PlaySession>,
        now: f64,
        textures: &mut Option<&mut crate::textures::Textures>,
    ) {
        let scorches = session.map_or(&[][..], |s| &s.explosions.scorches[..]);
        let blood = session.map_or(&[][..], |s| &s.gunfire.blood[..]);
        let blood_version = session.map_or(0, |s| s.gunfire.blood_version);
        let spit = session.map_or(&[][..], |s| &s.gunfire.spit[..]);
        let vivid = session.is_some_and(|s| s.gunfire.gore_level >= fio_sim::combat::VERHOEVEN);
        let key = (scorches.len(), blood_version, vivid);
        // Where the brushes are that have marks on them: these go along.
        let ways = |marks: &[fio_sim::combat::BloodDecal]| -> Vec<_> {
            let Some(s) = session else { return Vec::new() };
            let drawn = s.drawn_runtime();
            let way = |m: &fio_sim::combat::BloodDecal| {
                let on = m.on.as_ref()?;
                on.carried(fio_physics::MoverRuntime::runtime(&drawn, on.brush))
            };
            marks.iter().map(way).collect()
        };
        let carried = [ways(blood), ways(spit)];
        let stand = self.scorch_carried == carried;
        if self.scorch_seen == Some(key) && self.scorch_stands.contains(&now) && stand {
            return;
        }
        self.scorch_seen = Some(key);
        let live_scorches: Vec<_> = scorches
            .iter()
            .filter(|s| now - s.born < DECAL_LIFETIME)
            .collect();
        let live_blood: Vec<_> = blood
            .iter()
            .zip(&carried[0])
            .filter(|(s, _)| now - s.born < DECAL_LIFETIME)
            .collect();
        use fio_sim::combat::{SPIT_DISSOLVES, SPIT_LIFETIME};
        let live_spit: Vec<_> = spit
            .iter()
            .zip(&carried[1])
            .filter(|(s, _)| now - s.born < SPIT_LIFETIME + SPIT_DISSOLVES)
            .collect();
        // Until the first begins to fade.
        let born = live_scorches.iter().map(|s| s.born);
        let born = born.chain(live_blood.iter().map(|(s, _)| s.born));
        let first = born.fold(f64::INFINITY, f64::min);
        let goes = live_spit.iter().map(|(s, _)| s.born + SPIT_LIFETIME);
        self.scorch_stands = now..goes.fold(first + DECAL_LIFETIME - DECAL_FADE, f64::min);

        if !live_scorches.is_empty() && !self.scorch_tried {
            self.scorch_tried = true;
            self.scorch_image = textures
                .as_mut()
                .and_then(|t| t.asset_bytes(SCORCH_PATH))
                .and_then(|b| decode_image(&b));
        }
        if !(live_blood.is_empty() && live_spit.is_empty()) && !self.blood_tried {
            if let Some(t) = textures.as_mut() {
                self.blood_images = decode_blood_images(&mut **t);
                self.blood_tried = true;
            }
        }

        let mut rows: Vec<(f64, DecalInstance)> =
            Vec::with_capacity(live_scorches.len() + live_blood.len() + live_spit.len());
        for scorch in live_scorches {
            let model = box_matrix(
                scorch.centre,
                scorch.forward,
                scorch.width,
                scorch.depth,
                scorch.roll,
                None,
            );
            let age = now - scorch.born;
            let opacity = ((DECAL_LIFETIME - age) / DECAL_FADE.max(1e-6)).clamp(0.0, 1.0) as f32;
            rows.push((
                scorch.born,
                DecalInstance {
                    model,
                    inverse: box_inverse(&model),
                    params: [0.0, opacity, DECAL_IMAGE, 0.0],
                },
            ));
        }
        // (Of blood's pictures the fullest splash, each a little otherwise.)
        const SPLASH: u32 = 4;
        let spit = live_spit.into_iter().map(|m| (m, true));
        for ((mark, by), spit) in live_blood.into_iter().map(|m| (m, false)).chain(spit) {
            let deep = |depth: f64| {
                let m = box_matrix(
                    mark.centre,
                    mark.forward,
                    mark.width,
                    depth,
                    mark.roll,
                    Some(mark.height),
                );
                by.as_ref().map_or(m, |by| carried_box(m, by))
            };
            // Drawn deep enough for all of the picture to go round a corner.
            let model = deep(mark.depth.max(mark.width.hypot(mark.height)));
            let age = now - mark.born;
            let left = if spit {
                (SPIT_LIFETIME + SPIT_DISSOLVES - age) / SPIT_DISSOLVES
            } else {
                (DECAL_LIFETIME - age) / DECAL_FADE.max(1e-6)
            };
            let opacity = left.clamp(0.0, 1.0) as f32;
            let kind = match mark.kind {
                fio_sim::combat::BloodKind::Wall => 0.0,
                fio_sim::combat::BloodKind::Floor => 1.0,
            };
            rows.push((
                mark.born,
                DecalInstance {
                    model,
                    inverse: box_inverse(&deep(mark.depth)),
                    params: [
                        if spit {
                            (mark.variant * 8 + SPLASH) as f32
                        } else {
                            mark.variant as f32
                        },
                        opacity,
                        kind,
                        // (Bit 1: brighter, as on that screen. Bit 2: spit.)
                        f32::from(mark.mirrored)
                            + if vivid { 2.0 } else { 0.0 }
                            + if spit { 4.0 } else { 0.0 },
                    ],
                },
            ));
        }
        self.scorch_carried = carried;
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        if rows.len() > DECAL_CAPACITY {
            rows.drain(..rows.len() - DECAL_CAPACITY);
        }
        let decals: Vec<DecalInstance> = rows.into_iter().map(|(_, decal)| decal).collect();
        if decals != self.decals {
            self.decals = decals;
            self.decals_version += 1;
        }
    }

    /// What the view's pixels depend on here (the 3D view's redraw key):
    /// the rows' versions, and the clock while anything drawn moves with it.
    pub fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            self.fires_version,
            self.explosions_version,
            self.particles_version,
            self.hazes_version,
            self.trails.version,
            self.decals_version,
            self.drops_version,
        )
            .hash(&mut h);
        if self.animating {
            self.time.to_bits().hash(&mut h);
        }
        h.finish()
    }
}

fn py_max0(x: f64) -> f64 {
    if x > 0.0 {
        x
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A torch burnt with another map's flames: the numbers of the pictures
    /// began again with each map, and those uploaded stayed.
    #[test]
    fn an_animation_keeps_its_place_on_the_next_map() {
        let mut fx = Effects::default();
        for (n, path) in ["a.gif", "b.gif"].iter().enumerate() {
            fx.anims.push(Anim {
                size: (1, 1),
                frames: vec![vec![n as u8; 4]],
                cumulative: vec![0.1],
                held: fio_sim::pictures::hold(4).unwrap().into(),
            });
            fx.anim_ids.insert(path.to_string(), Some(n));
        }
        fx.anim_ids.insert("missing.gif".into(), None);
        fx.fires_version = 7;
        let mut next = fx.next_map();
        assert_eq!(next.anim("b.gif", &mut None), Some(1));
        assert_eq!(next.anims[1].frames[0], [1; 4]);
        assert!(!next.anim_ids.contains_key("missing.gif"));
        assert_eq!(next.fires_version, 8);
    }

    /// Carried a quarter round: its middle goes round the brush's, and its
    /// sides turn with it.
    #[test]
    fn a_marks_box_turns_with_its_brush() {
        let m = box_matrix([10.0, 0.0, 0.0], [1.0, 0.0, 0.0], 8.0, 4.0, 0.3, Some(6.0));
        let turn = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let out = carried_box(m, &(turn, [0.0; 3], [0.0, 5.0, 0.0]));
        assert_eq!(out[12..], [0.0, 15.0, 0.0, 1.0]);
        for c in 0..3 {
            let (a, b) = (&m[c * 4..c * 4 + 3], &out[c * 4..c * 4 + 3]);
            assert_eq!([-a[1], a[0], a[2]], [b[0], b[1], b[2]]);
        }
    }

    #[test]
    fn box_inverse_undoes_the_box() {
        let m = box_matrix([10.0, 2.0, -5.0], [0.0, -1.0, 0.0], 96.0, 48.0, 1.1, None);
        let inv = box_inverse(&m);
        // A corner of the unit cube, there and back.
        let p = [0.5f64, -0.5, 0.5, 1.0];
        let mul = |m: &[f32; 16], v: [f64; 4]| -> [f64; 4] {
            [0, 1, 2, 3].map(|r| (0..4).map(|c| m[c * 4 + r] as f64 * v[c]).sum())
        };
        let back = mul(&inv, mul(&m, p));
        for k in 0..4 {
            assert!((back[k] - p[k]).abs() < 1e-4, "{back:?}");
        }
    }

    #[test]
    fn a_still_shake_leaves_the_camera_alone_and_a_turn_turns_it() {
        let w = fio_sim::explosions::Wobble::default();
        let (e, f, u) = shaken([1.0, 2.0, 3.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], &w);
        assert!(
            (e[0] - 1.0).abs() < 1e-12 && (f[2] + 1.0).abs() < 1e-12 && (u[1] - 1.0).abs() < 1e-12
        );
        // Across: the eye moves against the view's right (the world moves right).
        let w = fio_sim::explosions::Wobble {
            across: 2.0,
            ..Default::default()
        };
        let (e, _, _) = shaken([0.0; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], &w);
        assert!((e[0] + 2.0).abs() < 1e-12, "{e:?}");
        // Yaw by 90 degrees about the camera's up: looking along -z, the
        // view turns so the world swings left; the camera faces -x.
        let w = fio_sim::explosions::Wobble {
            yaw: 90.0,
            ..Default::default()
        };
        let (_, f, _) = shaken([0.0; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], &w);
        assert!(f[0].abs() > 0.999, "{f:?}");
    }

    #[test]
    fn fire01_decodes_with_its_timings() {
        let root = fio_sim::assets::default_project_root();
        let Ok(bytes) = std::fs::read(root.join(FIRE_TEXTURES[0])) else {
            return;
        };
        let anim = decode_gif(&bytes).expect("fire01 decodes");
        assert_eq!(anim.size, (384, 512));
        assert_eq!(anim.frames.len(), anim.cumulative.len());
        // 20 ms a picture.
        assert!(anim
            .cumulative
            .iter()
            .enumerate()
            .all(|(i, t)| (t - 0.02 * (i + 1) as f32).abs() < 1e-4));
    }
}
