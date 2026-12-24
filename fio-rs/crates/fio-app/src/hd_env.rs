//! Advanced's environment on the GPU (`hd_high/environment.py`): the
//! environment map, the sky light volume, the sky's ambient and the
//! exposure that follows how much sky is over the view point.
//!
//! * The environment map (`_env_update_map`): 512 x 256, equirectangular,
//!   linear, with every mip level. Under a panorama sky it is the panorama
//!   decoded and multiplied by `PANORAMA_SKY_GAIN` (as `SKY_FRAG` mode 2
//!   draws it); indoors one colour, the map's dim ground. Made on the CPU
//!   (a bilinear read of the decoded panorama at each texel, a box filter
//!   down the levels, as `glGenerateMipmap`) and written only when the
//!   panorama, its fade step or the ground changes. The reflections
//!   (`hd_ssr.rs`) and the surfaces (`fs_hd`, the models) read it.
//! * The sky light volume (`_env_sky_light`, `fio_app::skylight`): built
//!   from the standing shadow casters when one of them changes (at most
//!   every `SKY_LIGHT_INTERVAL` while they keep changing), uploaded as a
//!   3D texture of two numbers a cell. None without a sky. With the
//!   console's `radiosity` a second one beside it, the light the surfaces
//!   give back (`fio_app::radiosity`).
//! * The sky's ambient (`_env_ambient`): the panorama's measured light
//!   (`sky::panorama_irradiance`) times the gain; the reflections'
//!   fallbacks (`_env_reflect_fallback`, `_env_indoor_colour`).
//! * The exposure (`_env_update_exposure`, `_env_view_openness`): between
//!   the indoor one (the lamps) and the outdoor one (the sky and the sun)
//!   by the share of upward rays from the view point that reach the sky
//!   (`skylight::sky_share`), measured every `OPENNESS_EVERY` frames and
//!   eased over `OPENNESS_SECONDS`.

use std::sync::Arc;

use fio_app::atmosphere::Atmosphere;
use fio_app::clouds::Clouds;
use fio_app::hd::{Look, Sky, PANORAMA_SKY_GAIN, TYPICAL_ALBEDO};
use fio_app::radiosity;
use fio_app::shadow_maps::Caster;
use fio_app::skylight::{self, Grid};

/// `ENV_MAP_SIZE`.
pub const ENV_SIZE: [u32; 2] = [512, 256];
/// Levels of the environment map (down to one texel across).
pub const ENV_LEVELS: u32 = 10;
/// `ENV_FADE_STEP`: a sky cycle's fade redraws the map in these steps.
pub const ENV_FADE_STEP: f64 = 1.0 / 64.0;
/// `ENV_DRIFT_DISTANCE`: the clouds' drift (in features) the map follows.
pub const ENV_DRIFT: f64 = 0.02;
/// `SKY_LIGHT_INTERVAL` (seconds).
pub const SKY_LIGHT_INTERVAL: f64 = 0.25;
/// `OPENNESS_EVERY` (frames), `OPENNESS_SECONDS`.
pub const OPENNESS_EVERY: u32 = 4;
pub const OPENNESS_SECONDS: f64 = 0.9;
/// Floats this adds to the 3D view's uniform (`U` from `sky_up` on).
/// The clouds' two rows are gfx.rs's to fill, as the sun's.
pub const U_FLOATS: usize = 16 * 4;

/// f32 to IEEE half, round to nearest even.
pub fn f16_bits(v: f32) -> u16 {
    let x = v.to_bits();
    let sign = ((x >> 16) & 0x8000) as u16;
    let exp = ((x >> 23) & 0xff) as i32;
    let mant = x & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = mant | 0x80_0000;
        let shift = (14 - e) as u32;
        let half = m >> shift;
        let rest = m & ((1 << shift) - 1);
        let mid = 1 << (shift - 1);
        let round = (rest > mid || (rest == mid && half & 1 == 1)) as u32;
        return sign | (half + round) as u16;
    }
    let half = ((e as u32) << 10) | (mant >> 13);
    let rest = mant & 0x1fff;
    let round = (rest > 0x1000 || (rest == 0x1000 && half & 1 == 1)) as u32;
    sign | (half + round) as u16
}

/// What the environment map holds.
#[derive(Clone, Debug, PartialEq)]
enum EnvKey {
    Ground(u64),
    Panorama {
        base: String,
        next: String,
        step: u64,
        /// The clouds over it, drifted this many `ENV_DRIFT`s.
        clouds: Option<(Clouds, [i64; 2])>,
    },
    /// A procedural sky, its clouds drifted this many `ENV_DRIFT`s.
    Atmosphere {
        sky: Box<Atmosphere>,
        drift: [i64; 2],
    },
}

/// What a volume is made from: its grid, the casters, and with `radiosity`
/// how many bounces, and the sun the surfaces stand in.
type VolumeKey = (Grid, Vec<Arc<Caster>>, Option<Bounces>);

/// `radiosity` asked for: how many bounces, under which sun.
pub type Bounces = (u8, Option<radiosity::Sun>);

/// A volume worked out: its texels, those of `radiosity`, and the textures
/// it found no colour of.
struct Volume {
    texels: Vec<u32>,
    bounced: Option<radiosity::Bounced>,
    colourless: Vec<u32>,
}

/// What `radiosity` adds to a volume: the bounces, and the casters' surfaces
/// with the textures' mean colours (asked for only when one is made).
pub struct Bounce<'a> {
    pub bounces: Bounces,
    pub surfaces: &'a dyn Fn() -> (Vec<Option<Arc<radiosity::Skin>>>, Vec<Option<[f64; 3]>>),
}

pub struct HdEnv {
    pub env_tex: wgpu::Texture,
    pub env_view: wgpu::TextureView,
    pub env_samp: wgpu::Sampler,
    pub noise: wgpu::TextureView,
    /// The clouds' noise (`fio_app::clouds`): one clear texel until
    /// a map has clouds and it is made.
    pub clouds: wgpu::TextureView,
    /// The panorama's map without the clouds that are drawn over it.
    bare: Option<wgpu::Texture>,
    /// Draws a procedural sky into the map (made for the first one).
    pipes: Option<crate::passes::atmosphere::EnvPipes>,
    /// A probe's picture as linear light, half the map's size, and which
    /// one it holds (`_env_reflect_map`); read instead of the map while
    /// `probe` is set.
    reflect: Option<(wgpu::Texture, wgpu::TextureView)>,
    reflect_key: Option<(u64, [u64; 3])>,
    probe: bool,
    pub vol_view: wgpu::TextureView,
    /// Bumped when the volume's texture is made again: the light group
    /// must be too.
    pub bind_version: u64,
    /// Bumped when anything the surfaces read changes (the view's key).
    pub version: u64,
    env_key: Option<EnvKey>,
    /// The volume's grid and what it was built from; when.
    grid: Option<Grid>,
    /// (The casters themselves and not their addresses, which a new one
    /// could be given again.)
    vol_key: Option<VolumeKey>,
    /// The light the surfaces give back (`radiosity`); one dark cell while
    /// that is off, and whether there is any.
    pub bounce_view: wgpu::TextureView,
    bounced: bool,
    /// The textures whose mean colour it was made without: they had none.
    colourless: Vec<u32>,
    vol_built: f64,
    /// The casters' bounds the grid was laid over (`grid_for`).
    vol_box: Option<([f64; 3], [f64; 3])>,
    /// A rebuild waits for the interval, or is being worked out.
    pub pending: bool,
    /// The next volume, worked out on a thread, and what it is made from.
    making: Option<(std::sync::mpsc::Receiver<Volume>, VolumeKey)>,
    /// `_env_ambient` (sky, horizon, ground), `_env_ground`.
    ambient: [[f64; 3]; 3],
    ground: [f64; 3],
    /// `_env_indoor_colour`'s level.
    indoor: f64,
    /// The exposure's measured sky light (`held`): the panorama's up.
    sky_up: [f64; 3],
    openness: Option<f64>,
    openness_target: f64,
    openness_time: Option<f64>,
    openness_frame: u32,
    openness_at: Option<[f64; 3]>,
}

fn texture3d(device: &wgpu::Device, size: [u32; 3], format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sky light volume"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: size[2],
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Python's noise texture, byte for byte (`_env_noise`): the film grain's
/// and the occlusion's.
pub fn noise_texture(device: &wgpu::Device, queue: &crate::uploads::Queue) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: 256,
        height: 256,
        depth_or_array_layers: 1,
    };
    let noise_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("noise"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        noise_tex.as_image_copy(),
        &fio_app::hd_noise::noise_bytes(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(256 * 4),
            rows_per_image: Some(256),
        },
        size,
    );
    noise_tex.create_view(&Default::default())
}

/// The clouds' noise, every level of it (`fio_app::clouds::noise`).
pub fn cloud_noise(
    device: &wgpu::Device,
    queue: &crate::uploads::Queue,
    levels: &[Vec<[u8; 4]>],
) -> wgpu::TextureView {
    let size = 1u32 << (levels.len() - 1);
    let extent = |k: u32| wgpu::Extent3d {
        width: (size >> k).max(1),
        height: (size >> k).max(1),
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("clouds"),
        size: extent(0),
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (k, level) in levels.iter().enumerate() {
        let mut to = tex.as_image_copy();
        to.mip_level = k as u32;
        let size = extent(k as u32);
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 4),
            rows_per_image: Some(size.height),
        };
        queue.write_texture(to, level.as_flattened(), layout, size);
    }
    tex.create_view(&Default::default())
}

impl HdEnv {
    pub fn new(device: &wgpu::Device, queue: &crate::uploads::Queue) -> HdEnv {
        let env_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hd environment map"),
            size: wgpu::Extent3d {
                width: ENV_SIZE[0],
                height: ENV_SIZE[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: ENV_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let env_view = env_tex.create_view(&Default::default());
        let env_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("hd environment"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        // One open cell while there is no volume.
        let vol = texture3d(device, [1, 1, 1], VOLUME_FORMAT);
        write_volume(queue, &vol, [1, 1, 1], &[light_texel([1.0, 1.0])]);
        let dark = dark_cell(device);
        let env = HdEnv {
            env_tex,
            env_view,
            env_samp,
            noise: noise_texture(device, queue),
            clouds: cloud_noise(device, queue, &[vec![[0, 0, 128, 128]]]),
            bare: None,
            pipes: None,
            reflect: None,
            reflect_key: None,
            probe: false,
            vol_view: vol.create_view(&Default::default()),
            bind_version: 0,
            version: 0,
            env_key: None,
            grid: None,
            vol_key: None,
            bounce_view: dark,
            bounced: false,
            colourless: Vec::new(),
            vol_built: f64::NEG_INFINITY,
            vol_box: None,
            pending: false,
            making: None,
            ambient: [[0.0; 3]; 3],
            ground: [0.0; 3],
            indoor: 0.0,
            sky_up: [0.0; 3],
            openness: None,
            openness_target: 1.0,
            openness_time: None,
            openness_frame: 0,
            openness_at: None,
        };
        env.write_env_constant(queue, [0.0; 3]);
        env
    }

    /// The clouds' noise is made (the light group must be made again).
    pub fn set_clouds(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        noise: &[Vec<[u8; 4]>],
    ) {
        self.clouds = cloud_noise(device, queue, noise);
        // The map drawn without it is drawn again.
        self.env_key = None;
        self.version += 1;
    }

    fn write_env_constant(&self, queue: &crate::uploads::Queue, c: [f64; 3]) {
        let texel = [c[0], c[1], c[2], 1.0].map(|v| f16_bits(v as f32));
        for level in 0..ENV_LEVELS {
            let (w, h) = ((ENV_SIZE[0] >> level).max(1), (ENV_SIZE[1] >> level).max(1));
            let data: Vec<u16> = (0..w * h).flat_map(|_| texel).collect();
            write_level(queue, &self.env_tex, level, w, h, &data);
        }
    }

    /// The sky this frame lights with: the look's, a panorama sky only
    /// while its picture is decoded.
    pub fn sky(look: &Look, sky: &fio_app::sky::SkyView) -> Sky {
        match look.sky {
            Sky::Panorama if sky.panoramas.get(&sky.frame.base).is_some() => Sky::Panorama,
            Sky::Procedural => Sky::Procedural,
            _ => Sky::None,
        }
    }

    /// The environment map and the sky's ambient for this frame
    /// (`_env_update_map`). `ambient` is the map's (display, without the
    /// tenth). Returns whether anything changed.
    /// `_env_update_reflections`: the probe nearest the view (its picture
    /// and place, at the probes' `version`), or none. Returns whether what
    /// [`HdEnv::reflections`] gives is another texture.
    pub fn set_probe(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        probe: Option<(&wgpu::TextureView, [f64; 3])>,
        version: u64,
    ) -> bool {
        let was = std::mem::replace(&mut self.probe, probe.is_some());
        if let Some((picture, at)) = probe {
            let key = (version, at.map(f64::to_bits));
            if self.reflect_key != Some(key) {
                self.reflect_key = Some(key);
                self.version += 1;
                let (map, _) = self.reflect.get_or_insert_with(|| {
                    let t = device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("hd reflection map"),
                        size: wgpu::Extent3d {
                            width: ENV_SIZE[0] / 2,
                            height: ENV_SIZE[1] / 2,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: ENV_LEVELS - 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: self.env_tex.format(),
                        usage: wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                    });
                    let v = t.create_view(&Default::default());
                    (t, v)
                });
                let pipes = self.pipes.get_or_insert_with(|| {
                    crate::passes::atmosphere::EnvPipes::new(device, self.env_tex.format())
                });
                pipes.draw_picture(device, queue, map, picture);
            }
        }
        if was != self.probe {
            self.version += 1;
        }
        was != self.probe
    }

    /// What reflections fall back on (`_env_reflection_texture`).
    pub fn reflections(&self) -> &wgpu::TextureView {
        match &self.reflect {
            Some((_, v)) if self.probe => v,
            _ => &self.env_view,
        }
    }

    /// `_env_reflection_gain` at the base `exposure`; 0 without a probe.
    pub fn probe_gain(&self, exposure: f64) -> f64 {
        if self.probe {
            fio_app::hd::key_value() / fio_app::hd::MID_GREY / exposure.max(1e-6)
        } else {
            0.0
        }
    }

    /// `time`: the clouds' clock; `eye`: where the map is seen from.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_map(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        time: f64,
        eye: [f64; 3],
        look: &Look,
        sky: &fio_app::sky::SkyView,
        ambient: [f64; 3],
    ) -> bool {
        let lifted = ambient.map(|a| a + 0.1);
        let level = TYPICAL_ALBEDO * fio_app::hd::luminance(fio_app::hd::to_linear(lifted));
        self.indoor = level;
        let mode = HdEnv::sky(look, sky);
        let f = &sky.frame;
        let key = match mode {
            Sky::Panorama => {
                let next = if !f.next.is_empty()
                    && f.blend > 0.0
                    && sky.panoramas.get(&f.next).is_some()
                {
                    f.next.clone()
                } else {
                    String::new()
                };
                let step = if next.is_empty() {
                    0
                } else {
                    (f64::from(f.blend) / ENV_FADE_STEP).round() as u64
                };
                EnvKey::Panorama {
                    base: f.base.clone(),
                    next: if step > 0 { next } else { String::new() },
                    step,
                    clouds: look
                        .clouds
                        .filter(|c| c.set && cloud_light(sky, &f.base, "", 0.0).is_some())
                        .map(|c| (c, drifts(&c, time))),
                }
            }
            _ => match &look.atmosphere {
                Some(a) if mode == Sky::Procedural => {
                    let drift = a.clouds.map_or([0; 2], |c| drifts(&c, time));
                    EnvKey::Atmosphere {
                        sky: Box::new(*a),
                        drift,
                    }
                }
                _ => EnvKey::Ground(level.to_bits()),
            },
        };
        // The exposure's sky: a sky cycle holds its first keyframe's.
        let gain = PANORAMA_SKY_GAIN;
        self.sky_up = match (mode, sky.panoramas.get(&f.exposure_sky)) {
            (Sky::Panorama, Some(p)) if !f.exposure_sky.is_empty() => p.light[0].map(|c| c * gain),
            _ => self.ambient[0],
        };
        if self.env_key.as_ref() == Some(&key) {
            return false;
        }
        match &key {
            EnvKey::Ground(_) => {
                self.ambient = [[0.0; 3]; 3];
                self.ground = [level; 3];
                self.write_env_constant(queue, self.ground);
            }
            EnvKey::Atmosphere { sky, .. } => {
                self.ambient = sky.light;
                self.ground = sky.ground;
                let pipes = self.pipes.get_or_insert_with(|| {
                    crate::passes::atmosphere::EnvPipes::new(device, self.env_tex.format())
                });
                pipes.draw(device, queue, &self.env_tex, &self.clouds, sky, time, eye);
            }
            EnvKey::Panorama {
                base,
                next,
                step,
                clouds,
            } => {
                let a = sky.panoramas.get(base).expect("decoded").clone();
                let b = if next.is_empty() {
                    None
                } else {
                    sky.panoramas.get(next).cloned()
                };
                let t = *step as f64 * ENV_FADE_STEP;
                let mix = |x: [f64; 3], y: Option<[f64; 3]>| match y {
                    Some(y) => [0, 1, 2].map(|i| x[i] + (y[i] - x[i]) * t),
                    None => x,
                };
                let light: [[f64; 3]; 4] =
                    std::array::from_fn(|k| mix(a.light[k], b.as_ref().map(|b| b.light[k])));
                self.ambient = [light[0], light[1], light[2]].map(|c| c.map(|v| v * gain));
                self.ground = light[2].map(|v| v * gain);
                let lit = clouds.and_then(|(c, _)| {
                    let light = cloud_light(sky, base, next, t)?;
                    Some((c, light))
                });
                if let Some((c, light)) = lit {
                    // The picture's own map is written when the picture
                    // changes; the clouds are drawn over it as they drift.
                    let same = matches!(&self.env_key, Some(EnvKey::Panorama { base: b, next: n, step: s, clouds: Some(_) })
                        if (b, n, s) == (base, next, step));
                    let bare = self.bare.get_or_insert_with(|| bare_map(device));
                    if !same {
                        let own = env_panorama(&a, b.as_deref(), t as f32, gain as f32);
                        write_half(queue, bare, 0, ENV_SIZE[0], ENV_SIZE[1], &own);
                    }
                    let pipes = self.pipes.get_or_insert_with(|| {
                        crate::passes::atmosphere::EnvPipes::new(device, self.env_tex.format())
                    });
                    let from = bare.create_view(&Default::default());
                    let how = (&c, &light, gain);
                    pipes.draw_over(
                        device,
                        queue,
                        &self.env_tex,
                        &self.clouds,
                        &from,
                        how,
                        time,
                        eye,
                    );
                } else {
                    self.bare = None;
                    self.write_env_panorama(queue, &a, b.as_deref(), t as f32, gain as f32);
                }
            }
        }
        if !matches!(key, EnvKey::Panorama { .. }) || self.sky_up == [0.0; 3] {
            self.sky_up = self.ambient[0];
        }
        self.env_key = Some(key);
        self.version += 1;
        true
    }

    /// `SKY_FRAG` mode 2 into every texel of level 0, then the levels.
    fn write_env_panorama(
        &self,
        queue: &crate::uploads::Queue,
        a: &fio_app::sky::Panorama,
        b: Option<&fio_app::sky::Panorama>,
        t: f32,
        gain: f32,
    ) {
        let [w, h] = ENV_SIZE;
        let mut level = env_panorama(a, b, t, gain);
        let (mut lw, mut lh) = (w, h);
        for k in 0..ENV_LEVELS {
            if k > 0 {
                let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
                let mut next = Vec::with_capacity((nw * nh) as usize);
                for y in 0..nh {
                    for x in 0..nw {
                        let mut s = [0.0f32; 4];
                        let mut n = 0.0;
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let (sx, sy) = ((x * 2 + dx).min(lw - 1), (y * 2 + dy).min(lh - 1));
                            let p = level[(sy * lw + sx) as usize];
                            for i in 0..4 {
                                s[i] += p[i];
                            }
                            n += 1.0;
                        }
                        next.push(s.map(|v| v / n));
                    }
                }
                level = next;
                lw = nw;
                lh = nh;
            }
            write_half(queue, &self.env_tex, k, lw, lh, &level);
        }
    }

    /// The sky light volume (`_env_sky_light`). `casters`: the standing
    /// shadow casters; `bounce`: with `radiosity` on. Returns whether the
    /// volume's texture was made again (the light group must be).
    #[allow(clippy::too_many_arguments)]
    pub fn sync_volume<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        sky: Sky,
        casters: impl Iterator<Item = &'a Arc<Caster>>,
        bounce: Option<Bounce>,
        camera: [f64; 3],
        now: f64,
    ) -> bool {
        if sky == Sky::None {
            if self.grid.take().is_some() {
                self.version += 1;
            }
            self.vol_key = None;
            return false;
        }
        let casters: Vec<&Arc<Caster>> = casters.collect();
        if casters.is_empty() {
            if self.grid.take().is_some() {
                self.version += 1;
            }
            return false;
        }
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for c in &casters {
            for a in 0..3 {
                low[a] = low[a].min(f64::from(c.lo[a]));
                high[a] = high[a].max(f64::from(c.hi[a]));
            }
        }
        let grid = skylight::grid_for(low.map(f64::floor), high.map(f64::ceil), Some(camera));
        let same = |k: &[Arc<Caster>]| {
            k.len() == casters.len() && k.iter().zip(&casters).all(|(a, b)| Arc::ptr_eq(a, b))
        };
        let bounces = bounce.as_ref().map(|b| b.bounces);
        if self
            .vol_key
            .as_ref()
            .is_some_and(|(g, k, s)| *g == grid && *s == bounces && same(k))
        {
            self.pending = false;
            self.making = None;
            return false;
        }
        self.vol_box = Some((low, high));
        let own: Vec<Arc<Caster>> = casters.into_iter().cloned().collect();
        let key = (grid, own.clone(), bounces);
        // The one there serves while the view is in it and the next is
        // worked out on a thread (tens of milliseconds, Python's frame
        // waits); none, or a view that left it, waits here.
        let serves = self
            .grid
            .is_some_and(|g| g.follows == grid.follows && (!g.follows || inside(&g, camera)));
        let (key, volume) = if serves {
            let done = self.making.as_ref().and_then(|(rx, _)| rx.try_recv().ok());
            match (done, self.making.take()) {
                (Some(v), Some((_, k))) => (k, v),
                (_, Some(m)) => {
                    self.making = Some(m);
                    self.pending = true;
                    return false;
                }
                (_, None) => {
                    self.pending = true;
                    if now - self.vol_built >= SKY_LIGHT_INTERVAL {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let coloured = bounce.map(|b| (b.bounces, (b.surfaces)()));
                        std::thread::spawn(move || {
                            let _ = tx.send(make_volume(&grid, &own, coloured));
                        });
                        self.making = Some((rx, key));
                    }
                    return false;
                }
            }
        } else {
            self.making = None;
            let coloured = bounce.map(|b| (b.bounces, (b.surfaces)()));
            (key, make_volume(&grid, &own, coloured))
        };
        let grid = key.0;
        // Looked at once more: what it was made from may have changed since.
        self.pending = serves;
        let size = grid.shape.map(|v| v as u32);
        self.colourless = volume.colourless;
        self.bounce_view = match &volume.bounced {
            Some(b) => {
                let size = b.size.map(|v| v as u32);
                let tex = texture3d(device, size, wgpu::TextureFormat::Rg11b10Ufloat);
                write_volume(queue, &tex, size, &b.texels);
                tex.create_view(&Default::default())
            }
            None if self.bounced => dark_cell(device),
            None => self.bounce_view.clone(),
        };
        self.bounced = volume.bounced.is_some();
        let tex = texture3d(device, size, VOLUME_FORMAT);
        write_volume(queue, &tex, size, &volume.texels);
        self.vol_view = tex.create_view(&Default::default());
        self.grid = Some(grid);
        self.vol_key = Some(key);
        self.vol_built = now;
        self.bind_version += 1;
        self.version += 1;
        true
    }

    /// The volume was made while some of its surfaces' textures were still
    /// loading, and now they are not: it is made again with their colours.
    pub fn colours_came(&mut self, textures: &fio_app::textures::Textures) -> bool {
        let came = !self.colourless.is_empty()
            && !textures.loading()
            && self.colourless.iter().any(|t| textures.mean(*t).is_some());
        if came {
            self.colourless.clear();
            self.vol_key = None;
        }
        came
    }

    /// The sun for `radiosity`, against the sky the exposure goes by: a
    /// sky cycle holds its first, so it does not have the volume remade.
    pub fn bounce_sun(&self, look: &Look) -> Option<radiosity::Sun> {
        look.sun
            .and_then(|s| radiosity::Sun::new(s.dir, s.rgb, self.sky_up))
    }

    /// Whether the volume, a window on a large map, should follow the view
    /// to `camera`.
    pub fn window_moved(&self, camera: [f64; 3]) -> bool {
        match (self.grid, self.vol_box) {
            (Some(g), Some((lo, hi))) if g.follows => {
                skylight::grid_for(lo.map(f64::floor), hi.map(f64::ceil), Some(camera)) != g
            }
            _ => false,
        }
    }

    /// The view's openness (`_env_view_openness`), eased; `boxes`: every
    /// shadow caster's box.
    pub fn openness(
        &mut self,
        sky: Sky,
        boxes: impl FnOnce() -> Vec<([f64; 3], [f64; 3])>,
        camera: [f64; 3],
        now: f64,
    ) -> f64 {
        if sky == Sky::None {
            return 1.0;
        }
        self.openness_frame += 1;
        if self.openness.is_none() || self.openness_frame >= OPENNESS_EVERY {
            self.openness_frame = 0;
            if self.openness_at != Some(camera) || self.openness.is_none() {
                self.openness_at = Some(camera);
                self.openness_target = skylight::sky_share(&boxes(), camera);
            }
        }
        match (self.openness, self.openness_time) {
            (Some(o), Some(t)) => {
                let elapsed = (now - t).clamp(0.0, 0.25);
                let blend = 1.0 - (-elapsed / OPENNESS_SECONDS).exp();
                let mut o = o + (self.openness_target - o) * blend;
                if (self.openness_target - o).abs() < 0.004 {
                    o = self.openness_target;
                }
                self.openness = Some(o);
            }
            _ => self.openness = Some(self.openness_target),
        }
        self.openness_time = Some(now);
        self.openness.unwrap_or(1.0)
    }

    /// Whether the exposure is still easing toward the openness measured.
    pub fn easing(&self) -> bool {
        self.openness.is_some_and(|o| o != self.openness_target)
    }

    /// The outdoor exposure's light (`scene_light` under the sky).
    /// `terrain`: a terrain is drawn, which a sky without a sun lights by
    /// the fixed one (`_TERRAIN_MAIN`).
    pub fn outdoor_light(&self, look: &Look, ambient: [f64; 3], terrain: bool) -> f64 {
        let (sun, elevation) = match look.sun {
            Some(s) => (s.rgb, look.sun_elevation),
            None if terrain => ([3.6, 3.15, 2.45], 54.0),
            None => ([0.0; 3], 0.0),
        };
        fio_app::hd::scene_light(self.sky_up, sun, elevation, ambient.map(|a| a + 0.1), 0.0)
    }

    /// What the reflections find where the frame has no answer
    /// (`_env_reflect_fallback`) and where no sky light reaches
    /// (`_env_indoor_colour`).
    pub fn fallback(&self, sky: Sky) -> [f64; 3] {
        match sky {
            Sky::None => self.ground,
            _ => self.ambient[1].map(|c| c * 0.45),
        }
    }
    pub fn indoor(&self) -> [f64; 3] {
        [self.indoor; 3]
    }

    /// The 3D view's uniform rows from `sky_up` on (see `U` in gfx.rs).
    pub fn uniforms(
        &self,
        sky: Sky,
        look: &Look,
        fog_on: bool,
        reflection_pass: bool,
        probe_gain: f64,
    ) -> [f32; U_FLOATS] {
        let [up, side, down] = self.ambient;
        let on = if sky == Sky::None { 0.0 } else { 1.0 };
        let (vol_on, origin, scale) = match self.grid.filter(|_| sky != Sky::None) {
            Some(g) => {
                let e = g.extent();
                (
                    if g.follows { 2.0 } else { 1.0 } + if self.bounced { 4.0 } else { 0.0 },
                    [
                        g.origin[0],
                        g.origin[1],
                        g.origin[2],
                        g.cell * skylight::SURFACE_OFFSET,
                    ],
                    [1.0 / e[0], 1.0 / e[1], 1.0 / e[2]],
                )
            }
            None => (0.0, [0.0; 4], [1.0; 3]),
        };
        let fallback = self.fallback(sky);
        let indoor = self.indoor();
        let haze = if fog_on || sky == Sky::None {
            0.0
        } else {
            look.haze
        };
        let top = (ENV_SIZE[0] as f64).log2() - if self.probe { 3.0 } else { 2.0 };
        let rows: [[f64; 4]; 16] = [
            [up[0] * on, up[1] * on, up[2] * on, vol_on],
            [side[0] * on, side[1] * on, side[2] * on, haze],
            [down[0] * on, down[1] * on, down[2] * on, look.haze_falloff],
            origin,
            [scale[0], scale[1], scale[2], top],
            [
                fallback[0],
                fallback[1],
                fallback[2],
                if reflection_pass { 0.0 } else { 1.0 },
            ],
            [indoor[0], indoor[1], indoor[2], probe_gain],
            // The sun and its shadow (filled by the sun's shadow map).
            [0.0; 4],
            [0.0; 4],
            [0.0; 4],
            [0.0; 4],
            [0.0; 4],
            [0.0; 4],
            [0.0; 4],
            // The clouds.
            [0.0; 4],
            [0.0; 4],
        ];
        let mut out = [0.0f32; U_FLOATS];
        for (k, r) in rows.iter().enumerate() {
            for i in 0..4 {
                out[k * 4 + i] = r[i] as f32;
            }
        }
        out
    }
}

/// How many `ENV_DRIFT`s the clouds have drifted.
fn drifts(c: &Clouds, time: f64) -> [i64; 2] {
    c.drift(time).map(|d| (d / ENV_DRIFT).floor() as i64)
}

/// The light of the clouds over panorama `base`, `next` faded in by `t`;
/// none until they are measured.
fn cloud_light(
    sky: &fio_app::sky::SkyView,
    base: &str,
    next: &str,
    t: f64,
) -> Option<fio_app::clouds::Light> {
    let of = |path: &str| sky.panoramas.get(path).and_then(|p| p.clouds);
    let base = of(base)?;
    Some(of(next).map_or(base, |next| base.mix(&next, t)))
}

/// Level 0 of the environment map, to be read alone.
fn bare_map(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("hd environment map without clouds"),
        size: wgpu::Extent3d {
            width: ENV_SIZE[0],
            height: ENV_SIZE[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// `SKY_FRAG` mode 2 at every texel of level 0; alpha as the picture's (how
/// much of it is sky, once clouds asked).
fn env_panorama(
    a: &fio_app::sky::Panorama,
    b: Option<&fio_app::sky::Panorama>,
    t: f32,
    gain: f32,
) -> Vec<[f32; 4]> {
    let [w, h] = ENV_SIZE;
    let mut level: Vec<[f32; 4]> = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let mut c = bilinear(a, u, v);
            if let Some(b) = b {
                let d = bilinear(b, u, v);
                c = [0, 1, 2, 3].map(|i| c[i] + (d[i] - c[i]) * t);
            }
            let lin = |v: f32| v.max(0.0).powf(2.2) * gain;
            level.push([lin(c[0]), lin(c[1]), lin(c[2]), c[3]]);
        }
    }
    level
}

fn write_half(
    queue: &crate::uploads::Queue,
    tex: &wgpu::Texture,
    level: u32,
    w: u32,
    h: u32,
    texels: &[[f32; 4]],
) {
    let data: Vec<u16> = texels.iter().flat_map(|p| p.map(f16_bits)).collect();
    write_level(queue, tex, level, w, h, &data);
}

/// The panorama's colour (display, 0..1) and alpha at `u`, `v` (v down from the
/// top), read as a linear filter reads level 0: wrapping across, clamped
/// at the poles.
fn bilinear(p: &fio_app::sky::Panorama, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (p.width as i64, p.height as i64);
    let x = u * w as f32 - 0.5;
    let y = v * h as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let texel = |xi: i64, yi: i64| -> [f32; 4] {
        let xi = xi.rem_euclid(w);
        let yi = yi.clamp(0, h - 1);
        let i = ((yi * w + xi) * 4) as usize;
        [0, 1, 2, 3].map(|c| f32::from(p.rgba[i + c]) / 255.0)
    };
    let (x0, y0) = (x0 as i64, y0 as i64);
    let a = texel(x0, y0);
    let b = texel(x0 + 1, y0);
    let c = texel(x0, y0 + 1);
    let d = texel(x0 + 1, y0 + 1);
    [0, 1, 2, 3].map(|i| {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bottom = c[i] + (d[i] - c[i]) * fx;
        top + (bottom - top) * fy
    })
}

fn write_level(
    queue: &crate::uploads::Queue,
    tex: &wgpu::Texture,
    level: u32,
    w: u32,
    h: u32,
    data: &[u16],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: level,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 8),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}

/// Whether `p` is in the grid's middle, clear of its eased rim.
fn inside(g: &Grid, p: [f64; 3]) -> bool {
    let e = g.extent();
    [0, 2].into_iter().all(|a| {
        let q = (p[a] - g.origin[a]) / e[a];
        (0.1..=0.9).contains(&q)
    })
}

const VOLUME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// Bound for the bounced light while there is none.
fn dark_cell(device: &wgpu::Device) -> wgpu::TextureView {
    let tex = texture3d(device, [1, 1, 1], wgpu::TextureFormat::Rg11b10Ufloat);
    tex.create_view(&Default::default())
}

/// A cell of `Rg16Float`: its light and whether it is open.
fn light_texel(t: [f32; 2]) -> u32 {
    u32::from(f16_bits(t[0])) | u32::from(f16_bits(t[1])) << 16
}

/// The volume of `casters`; `coloured`: with `radiosity` on, the bounces and
/// each caster's surfaces, with the textures' mean colours.
#[allow(clippy::type_complexity)]
fn make_volume(
    grid: &Grid,
    casters: &[Arc<Caster>],
    coloured: Option<(
        Bounces,
        (Vec<Option<Arc<radiosity::Skin>>>, Vec<Option<[f64; 3]>>),
    )>,
) -> Volume {
    let solids: Vec<(u32, skylight::Solid)> = casters
        .iter()
        .zip(0..)
        .filter_map(|(c, row)| Some((row, skylight::solid_of(c)?)))
        .collect();
    let texels = |solid: &[bool], light: &[f32]| {
        let texels = skylight::texels(light, solid);
        texels.into_iter().map(light_texel).collect()
    };
    let Some(((bounces, sun), (skins, means))) = coloured else {
        let solid = skylight::voxelise(solids.iter().map(|s| &s.1), grid);
        let light = skylight::spread(&solid, grid, skylight::SPREAD);
        return Volume {
            texels: texels(&solid, &light),
            bounced: None,
            colourless: Vec::new(),
        };
    };
    let filled = skylight::voxelise_by(solids.iter().map(|s| (s.0, &s.1)), grid);
    let solid: Vec<bool> = filled.iter().map(|f| *f != 0).collect();
    let light = skylight::spread(&solid, grid, skylight::SPREAD);
    let (colours, colourless) = radiosity::colours(skins.iter().map(Option::as_deref), &means);
    Volume {
        texels: texels(&solid, &light),
        bounced: Some(radiosity::bounce(
            &filled, &light, grid, &colours, sun, bounces,
        )),
        colourless,
    }
}

fn write_volume(queue: &wgpu::Queue, tex: &wgpu::Texture, size: [u32; 3], texels: &[u32]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: Some(size[1]),
        },
        wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: size[2],
        },
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn half_floats() {
        use super::f16_bits;
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(0.0), 0);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(65504.0), 0x7bff);
        assert_eq!(f16_bits(1e9), 0x7c00);
        assert_eq!(f16_bits(0.333_333_34), 0x3555);
        assert_eq!(f16_bits(6.0e-8), 0x0001);
    }
}

/// The light group's entries for the environment (bindings 10 to 12, 15
/// and 16): the sky light volume, the light bounced in it, the environment map, its sampler and the
/// noise.
pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 5] {
    let tex = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    [
        tex(10, wgpu::TextureViewDimension::D3),
        tex(11, wgpu::TextureViewDimension::D2),
        tex(15, wgpu::TextureViewDimension::D2),
        tex(16, wgpu::TextureViewDimension::D3),
        wgpu::BindGroupLayoutEntry {
            binding: 12,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ]
}

/// The device limits the renderer asks for: the Advanced map shader
/// samples more than the default 16 textures in its fragment stage.
pub fn limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    wgpu::Limits {
        // The terrains' painted tiles, a layer each.
        max_texture_array_layers: adapter.limits().max_texture_array_layers.clamp(256, 2048),
        max_sampled_textures_per_shader_stage: adapter
            .limits()
            .max_sampled_textures_per_shader_stage
            .clamp(16, 32),
        ..Default::default()
    }
}

#[cfg(test)]
#[path = "radiosity_tests.rs"]
mod radiosity_tests;
