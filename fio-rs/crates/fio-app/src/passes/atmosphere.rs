//! Advanced's procedural sky on the GPU (`environment.SKY_FRAG`): the
//! atmosphere's daylight, a layer of clouds that drift with the wind and
//! the sun's disc, drawn behind what the opaque world left uncovered; and
//! the same into the environment map ([`EnvPipes`]), its mip levels after
//! it. The light it gives is `fio_app::atmosphere`'s. Classic shows the
//! map's panorama.
//!
//! The clouds' shader is here too ([`CLOUD_WGSL`]), for this sky, for the
//! panoramas and the plain background (`passes/sky.rs`) and for the shadows
//! on the world. They drift in Play and stand still in the editor, so that
//! an idle view stays idle.

use crate::multisample::Sampled;
use fio_app::atmosphere::{Atmosphere, SUN_DISC};
use fio_app::clouds::{self, Clouds};
use fio_app::drawn::{Begin as _, Draw as _};

use super::{Build, ScenePass, Stage, Sync, View};

/// The cloud layer (`fio_app::clouds`): part of whatever sky is drawn, no
/// geometry of its own. A ray going up meets a slightly curved ceiling, and
/// one read of a noise there is the cloud: its shape and the puffs on it,
/// and how the shape changes toward the sun, which is how much of it the
/// light comes through.
///
/// This is what the sky ([`CLOUD_SKY_WGSL`]) and the shadows
/// ([`CLOUD_SHADE_WGSL`]) share. `shape`: cover, softness, height, 1 / a
/// cloud's size; `off`: how far they have drifted (w in the view's rows: a
/// slow sway of the shapes against their puffs).
pub const CLOUD_WGSL: &str = r#"
struct CloudLayer {
    // (off.z: the sway; off.w: how much the layer covers at most.)
    shape: vec4<f32>, off: vec4<f32>,
    // Toward the sun (w: how much a thin edge before it glows).
    sun: vec4<f32>,
    // Its light and its underside (w: the sky's own colour in them).
    lit: vec4<f32>, dark: vec4<f32>,
};
// Tiles of the noise a cloud (1 / `clouds::TILE`).
const CLOUD_ONE: f32 = 0.17857;
// A texel's four numbers.
fn cloud_of(t: vec4<f32>) -> vec4<f32> { return t * 6.0 - 3.0; }
fn cloud_edge(cover: f32) -> f32 { return mix(0.80, 0.22, cover); }
// Mean 0.5, deviation 0.13 (as `atmosphere.rs` `share` takes it): the large
// shapes `a` and the puffs on them.
fn cloud_field(a: f32, puffs: f32) -> f32 { return 0.5 + 0.13 * (0.80 * a + puffs); }
"#;

/// The shadow they cast on the world (Advanced), in one read; `cloud_texel`
/// is gfx.rs's.
pub const CLOUD_SHADE_WGSL: &str = r#"
// How much cloud is over `q`, for the shadow it casts, at one level (a
// shadow's edge is soft).
fn cloud_shade(at: vec2<f32>, shape: vec4<f32>, off: vec4<f32>) -> f32 {
    let q = at * shape.w + off.xy;
    let t = cloud_of(cloud_texel(q * CLOUD_ONE, 1.5));
    let n = cloud_field(t.x + dot(t.zw, vec2<f32>(off.w, -off.w)), 0.57 * t.y);
    let lo = cloud_edge(shape.x);
    return smoothstep(lo, lo + shape.y, n);
}
"#;

/// The sky with them over it. `sky_texel` is the including module's: the
/// noise at `uv`, detail level `lod`.
pub const CLOUD_SKY_WGSL: &str = r#"
// The sky's colour `sky` toward `d` with the clouds over it, and how much
// of it they cover. `pixel`: the angle a pixel sees.
fn clouds_over(sky: vec3<f32>, d: vec3<f32>, eye: vec3<f32>, pixel: f32, c: CloudLayer) -> vec4<f32> {
    // Only a ray going up from under the layer meets it: nothing is read
    // for any other (nor behind a skyline), and its other side is never seen.
    let up = c.shape.z - eye.y;
    if (d.y <= 0.004 || up <= 0.0 || c.off.w <= 0.0) { return vec4<f32>(sky, 0.0); }
    let far = 1.0 / (d.y + 0.07);
    let q = (eye.xz + d.xz * (up * far)) * c.shape.w;
    // The detail level by a pixel's size on the ceiling: no shimmer far off.
    let size = pixel * up * c.shape.w * far * sqrt(far);
    let lo = cloud_edge(c.shape.x);
    var t = cloud_of(sky_texel((q + c.off.xy) * CLOUD_ONE, log2(size * CLOUD_ONE * 512.0)));
    // Swayed against their puffs, so that they change as they go.
    t.x += dot(t.zw, vec2<f32>(c.off.z, -c.off.z));
    let puffs = 0.57 * t.y;
    let n = cloud_field(t.x, puffs);
    let dens = smoothstep(lo, lo + c.shape.y, n);
    if (dens <= 0.0) { return vec4<f32>(sky, 0.0); }
    // The shape a step toward the sun, from how it changes that way.
    let e = t.x + dot(t.zw, c.sun.xz) / max(length(c.sun.xz), 0.25);
    let behind = smoothstep(lo - 0.08, lo + c.shape.y + 0.10, cloud_field(1.19 * e, 0.35 * puffs));
    let thick = clamp((n - lo) / (c.shape.y + 0.14), 0.0, 1.0);
    let light = clamp(1.18 - 0.62 * behind - 0.42 * thick + 0.20 * puffs * dens, 0.0, 1.0);
    let hue = mix(sky, vec3<f32>(dot(sky, vec3<f32>(0.2126, 0.7152, 0.0722))), 0.5);
    var cloud = mix(c.dark.rgb + hue * c.dark.w, c.lit.rgb + hue * c.lit.w, light);
    // (To the 32nd.)
    var toward = max(dot(d, c.sun.xyz), 0.0);
    toward *= toward; toward *= toward; toward *= toward; toward *= toward; toward *= toward;
    cloud += c.lit.rgb * (c.sun.w * toward * (1.0 - dens));
    // Thinned into the horizon's haze, and away as the eye comes up to them.
    let cover = dens * c.off.w * smoothstep(0.004, 0.16, d.y) * min(up * 0.0025, 1.0);
    return vec4<f32>(mix(sky, cloud, cover), cover);
}
"#;

/// `fioAtmosphere` and the clouds before it.
const SKY_WGSL: &str = r#"
struct Atmo {
    // Toward the sun; its light (w: its disc's gain).
    sun_dir: vec4<f32>, sun: vec4<f32>,
    // Turbidity, rayleigh, mie, mie g; the ground's colour.
    air: vec4<f32>, ground: vec4<f32>,
    clouds: CloudLayer,
    // The eye (the environment map's).
    eye: vec4<f32>,
};
const ATMO_PI: f32 = 3.14159265358979;
fn atmosphere(dir: vec3<f32>) -> vec3<f32> {
    let sun_y = clamp(atmo.sun_dir.y, -1.0, 1.0);
    let sun_e = 1000.0 * max(0.0, 1.0 - exp(-((1.6110731556870734 - acos(sun_y)) / 1.5)));
    let sunfade = 1.0 - clamp(1.0 - exp(sun_y), 0.0, 1.0);
    let beta_r = vec3<f32>(5.804542996261093e-6, 1.3562911419845635e-5, 3.0265902468824876e-5) * (atmo.air.y - (1.0 - sunfade));
    // MIE_CONST * 10E-18, worked out: neither end is near f32's.
    let beta_m = 0.434 * (0.2 * atmo.air.x) * vec3<f32>(1.8399918514433978e-3, 2.7798023919660528e-3, 4.0790479543861094e-3) * atmo.air.z;
    let zenith = acos(clamp(dir.y, 0.0, 1.0));
    let inverse = 1.0 / (cos(zenith) + 0.15 * pow(93.885 - degrees(zenith), -1.253));
    let fex = exp(-(beta_r * 8.4e3 * inverse + beta_m * 1.25e3 * inverse));
    let c = dot(dir, atmo.sun_dir.xyz);
    let half_c = c * 0.5 + 0.5;
    let r = beta_r * (3.0 / (16.0 * ATMO_PI)) * (1.0 + half_c * half_c);
    let g = atmo.air.w;
    let m = beta_m * (1.0 / (4.0 * ATMO_PI)) * ((1.0 - g * g) / pow(max(1.0 - 2.0 * g * c + g * g, 1.0e-9), 1.5));
    let scatter = sun_e * ((r + m) / max(beta_r + beta_m, vec3<f32>(1.0e-30)));
    var lin = pow(max(scatter * (1.0 - fex), vec3<f32>(0.0)), vec3<f32>(1.5));
    lin *= mix(vec3<f32>(1.0), sqrt(max(scatter * fex, vec3<f32>(0.0))), clamp(pow(1.0 - sun_y, 5.0), 0.0, 1.0));
    let colour = (lin + 0.1 * fex) * 0.04 + vec3<f32>(0.0, 0.0003, 0.00075);
    return pow(max(colour, vec3<f32>(0.0)), vec3<f32>(1.0 / (1.2 + 1.2 * sunfade)));
}
fn atmosphere_sky(dir: vec3<f32>, eye: vec3<f32>, pixel: f32, disc: bool) -> vec3<f32> {
    var sky = atmosphere(normalize(vec3<f32>(dir.x, max(dir.y, 0.0), dir.z)));
    let c = dot(dir, atmo.sun_dir.xyz);
    let sun = atmo.sun.rgb;
    var cover = 0.0;
    if (atmo.clouds.shape.x > 0.0) {
        let over = clouds_over(sky, dir, eye, pixel, atmo.clouds);
        sky = over.rgb;
        cover = over.a;
    }
    if (disc) {
        sky += sun * atmo.sun.w * smoothstep(0.99972, 0.99990, c) * (1.0 - cover) * step(0.0, dir.y);
    }
    return mix(sky, atmo.ground.rgb, 1.0 - smoothstep(-0.12, 0.0, dir.y));
}
"#;

/// Floats of `Atmo`.
const ROWS: usize = 40;

/// `Atmo`, at `time` seconds.
fn rows(a: &Atmosphere, time: f64, eye: [f64; 3]) -> [f32; ROWS] {
    let (d, s, g) = (a.sun_dir, a.sun_rgb, a.ground);
    let mut out = [0.0; ROWS];
    let own = [
        [d[0], d[1], d[2], 0.0],
        [s[0], s[1], s[2], SUN_DISC],
        [a.turbidity, a.rayleigh, a.mie, a.mie_g],
        [g[0], g[1], g[2], 0.0],
    ]
    .map(|r| r.map(|v| v as f32));
    out[..16].copy_from_slice(own.as_flattened());
    if let Some(c) = &a.clouds {
        out[16..24].copy_from_slice(&cloud_rows(Some(c), 0.0, time));
        // (The layer's `off`: the sway third, all of it covers.)
        out[22] = out[23];
        out[23] = 1.0;
        // Clouds are whiter than the sun that lights them.
        let grey = fio_app::hd::luminance(s);
        let w = s.map(|v| 0.35 * v + 0.65 * grey);
        let of = |sun: f64, sky: f64| [w[0] * sun, w[1] * sun, w[2] * sun, sky];
        let light =
            [[d[0], d[1], d[2], 0.8], of(0.58, 0.5), of(0.09, 0.55)].map(|r| r.map(|v| v as f32));
        out[24..36].copy_from_slice(light.as_flattened());
    }
    out[36..39].copy_from_slice(&eye.map(|v| v as f32));
    out
}

/// The view's rows for the clouds (`U.cloud`, `U.cloud_off`): `shadows`
/// how dark theirs are (z, 0 none); w the sway.
pub fn cloud_rows(c: Option<&Clouds>, shadows: f64, time: f64) -> [f32; 8] {
    let Some(c) = c else { return [0.0; 8] };
    let [x, z] = c.drift(time);
    let (height, size) = (clouds::HEIGHT, 1.0 / clouds::SIZE);
    let dark = c.shadows * shadows;
    [c.cover, c.softness, height, size, x, z, dark, c.sway(time)].map(|v| v as f32)
}

fn uniform(d: &wgpu::Device) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("atmosphere"),
        size: ROWS as u64 * 4,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

const UNIFORM: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

/// The sky behind the world: Advanced's alone.
#[derive(Default)]
pub struct Atmo {
    made: Option<Made>,
    seen: Option<[f32; ROWS]>,
    on: bool,
    version: u64,
}

struct Made {
    pipe: Sampled,
    params: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

impl Made {
    fn new(b: &Build<'_>) -> Made {
        let d = b.device;
        let own = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("atmosphere"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: UNIFORM,
                count: None,
            }],
        });
        let wgsl = || {
            format!(
                "@group(3) @binding(0) var<uniform> atmo: Atmo;\n{CLOUD_SKY_WGSL}{SKY_WGSL}{DRAW}"
            )
        };
        let module = b.module("atmosphere", &wgsl());
        let again = b.again("atmosphere", wgsl);
        let pipe = Sampled::new(
            d,
            again,
            &crate::later::RenderPipelineDescriptor {
                label: Some("atmosphere"),
                layout: Some(&b.layout("atmosphere", &[&own])),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("atmo_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some("atmo_fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(b.format.into())],
                }),
                primitive: Default::default(),
                // At the far plane, as the panorama.
                depth_stencil: Some(b.depth(false)),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            },
        );
        let params = uniform(d);
        let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atmosphere"),
            layout: &own,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            }],
        });
        Made { pipe, params, bind }
    }
}

impl ScenePass for Atmo {
    fn name(&self) -> &'static str {
        "atmosphere"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.made = b.map(Made::new);
        self.seen = None;
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let atmosphere = s.scene.look.atmosphere.filter(|_| s.advanced);
        if atmosphere.is_some() != self.on {
            self.on = atmosphere.is_some();
            self.version += 1;
        }
        let (Some(a), Some(made)) = (atmosphere, &self.made) else {
            return;
        };
        let data = rows(&a, s.scene.sky_time, [0.0; 3]);
        if self.seen != Some(data) {
            self.seen = Some(data);
            self.version += 1;
            s.queue
                .write_buffer(&made.params, 0, bytemuck::cast_slice(&data));
            s.uploaded += ROWS * 4;
        }
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Sky]
    }

    fn free_samples(&mut self) {
        if let Some(m) = &mut self.made {
            m.pipe.free();
        }
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let Some(made) = self.made.as_ref().filter(|_| self.on && view.hd) else {
            return;
        };
        pass.set_pipeline(made.pipe.at(view.samples));
        pass.set_bind_group(3, &made.bind, &[]);
        pass.draw_list(0..3, 0..1);
    }
}

const DRAW: &str = r#"
fn sky_texel(uv: vec2<f32>, lod: f32) -> vec4<f32> { return cloud_texel(uv, lod); }
struct AO { @builtin(position) pos: vec4<f32>, @location(0) dir: vec3<f32> };
@vertex fn atmo_vs(@builtin(vertex_index) vi: u32) -> AO {
    var p = vec2<f32>(-1.0, -1.0);
    if (vi == 1u) { p = vec2<f32>(3.0, -1.0); } else if (vi == 2u) { p = vec2<f32>(-1.0, 3.0); }
    let sx = length(vec3<f32>(u.vp[0][0], u.vp[1][0], u.vp[2][0]));
    let sy = length(vec3<f32>(u.vp[0][1], u.vp[1][1], u.vp[2][1]));
    var o: AO;
    o.dir = cross(u.up.xyz, u.right.xyz) + u.right.xyz * (p.x / sx) + u.up.xyz * (p.y / sy);
    o.pos = vec4<f32>(p, 1.0, 1.0);
    return o;
}
@fragment fn atmo_fs(i: AO) -> @location(0) vec4<f32> {
    let d = normalize(i.dir);
    return vec4<f32>(atmosphere_sky(d, u.cam.xyz, length(dpdx(d)), true), 1.0);
}
"#;

/// Draws the sky into the environment map, and any map's mip levels.
pub struct EnvPipes {
    sky: crate::later::RenderPipeline,
    mip: crate::later::RenderPipeline,
    picture: crate::later::RenderPipeline,
    /// A panorama's map with the clouds over it.
    over: crate::later::RenderPipeline,
    sky_layout: wgpu::BindGroupLayout,
    over_layout: wgpu::BindGroupLayout,
    mip_layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    noise_samp: wgpu::Sampler,
    linear: wgpu::Sampler,
}

impl EnvPipes {
    pub fn new(d: &crate::later::Device, format: wgpu::TextureFormat) -> EnvPipes {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let tex = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let samp = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("environment map"),
                entries,
            })
        };
        let sky_layout = layout(&[entry(0, UNIFORM), entry(1, tex), entry(2, samp)]);
        let over_layout = layout(&[
            entry(0, UNIFORM),
            entry(1, tex),
            entry(2, samp),
            entry(3, tex),
        ]);
        let mip_layout = layout(&[entry(0, tex), entry(1, samp)]);
        let pipe = |wgsl: String, fs: &str, layout: &wgpu::BindGroupLayout| {
            let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("environment map"),
                source: wgpu::ShaderSource::Wgsl((wgsl + FULL_VS).into()),
            });
            d.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("environment map"),
                layout: Some(&d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("environment map"),
                    bind_group_layouts: &[Some(layout)],
                    ..Default::default()
                })),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("full_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = |mode| {
            d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("environment map"),
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        let map = format!("{MAP}{CLOUD_WGSL}{CLOUD_SKY_WGSL}{SKY_WGSL}");
        EnvPipes {
            sky: pipe(map.clone(), "map_fs", &sky_layout),
            over: pipe(map, "over_fs", &over_layout),
            mip: pipe(MIP.to_string(), "mip_fs", &mip_layout),
            picture: pipe(MIP.to_string(), "picture_fs", &mip_layout),
            sky_layout,
            over_layout,
            mip_layout,
            params: uniform(d),
            noise_samp: sampler(wgpu::AddressMode::Repeat),
            linear: sampler(wgpu::AddressMode::ClampToEdge),
        }
    }

    /// The sky `a` at `time`, seen from `eye`, into `map` and its levels.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        d: &wgpu::Device,
        q: &crate::uploads::Queue,
        map: &wgpu::Texture,
        noise: &wgpu::TextureView,
        a: &Atmosphere,
        time: f64,
        eye: [f64; 3],
    ) {
        self.draw_rows(d, q, map, noise, &rows(a, time, eye), None);
    }

    /// The panorama's map `from` (linear; alpha: how much of it is sky) with
    /// the clouds `c` over it in its own light, into `map` and its levels.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_over(
        &self,
        d: &wgpu::Device,
        q: &crate::uploads::Queue,
        map: &wgpu::Texture,
        noise: &wgpu::TextureView,
        from: &wgpu::TextureView,
        (c, light, gain): (&Clouds, &clouds::Light, f64),
        time: f64,
        eye: [f64; 3],
    ) {
        let mut out = [0.0; ROWS];
        out[16..24].copy_from_slice(&cloud_rows(Some(c), 0.0, time));
        out[22] = out[23];
        out[23] = light.most as f32;
        let sun = if c.sun_set { c.sun } else { light.sun };
        out[24..27].copy_from_slice(&sun.map(|v| v as f32));
        out[27] = 0.2;
        let linear = |c: [f64; 3]| c.map(|v| (v.max(0.0).powf(2.2) * gain) as f32);
        out[28..31].copy_from_slice(&linear(light.lit));
        out[32..35].copy_from_slice(&linear(light.dark));
        out[36..39].copy_from_slice(&eye.map(|v| v as f32));
        self.draw_rows(d, q, map, noise, &out, Some(from));
    }

    fn draw_rows(
        &self,
        d: &wgpu::Device,
        q: &crate::uploads::Queue,
        map: &wgpu::Texture,
        noise: &wgpu::TextureView,
        rows: &[f32; ROWS],
        over: Option<&wgpu::TextureView>,
    ) {
        q.write_buffer(&self.params, 0, bytemuck::cast_slice(rows));
        let view = wgpu::BindingResource::TextureView;
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let mut entries = vec![
            entry(0, self.params.as_entire_binding()),
            entry(1, view(noise)),
            entry(2, wgpu::BindingResource::Sampler(&self.noise_samp)),
        ];
        entries.extend(over.map(|o| entry(3, view(o))));
        let (pipe, layout) = match over {
            Some(_) => (&self.over, &self.over_layout),
            None => (&self.sky, &self.sky_layout),
        };
        let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("environment map"),
            layout,
            entries: &entries,
        });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("environment map"),
        });
        full(&mut enc, &level(map, 0), pipe, &bind);
        self.levels(d, &mut enc, map);
        q.submit([enc.finish()]);
    }

    /// The display picture `from` as linear light into `map` and its levels
    /// (`SKY_FRAG`'s mode 2).
    pub fn draw_picture(
        &self,
        d: &wgpu::Device,
        q: &crate::uploads::Queue,
        map: &wgpu::Texture,
        from: &wgpu::TextureView,
    ) {
        let bind = self.one(d, from);
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("reflection map"),
        });
        full(&mut enc, &level(map, 0), &self.picture, &bind);
        self.levels(d, &mut enc, map);
        q.submit([enc.finish()]);
    }

    fn one(&self, d: &wgpu::Device, from: &wgpu::TextureView) -> wgpu::BindGroup {
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("environment map level"),
            layout: &self.mip_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(from),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.linear),
                },
            ],
        })
    }

    /// `glGenerateMipmap`: each level the one above, halved.
    pub fn levels(&self, d: &wgpu::Device, enc: &mut wgpu::CommandEncoder, map: &wgpu::Texture) {
        for k in 1..map.mip_level_count() {
            let bind = self.one(d, &level(map, k - 1));
            full(enc, &level(map, k), &self.mip, &bind);
        }
    }
}

fn level(map: &wgpu::Texture, k: u32) -> wgpu::TextureView {
    map.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: k,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

fn full(
    enc: &mut wgpu::CommandEncoder,
    to: &wgpu::TextureView,
    pipe: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
) {
    let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
        label: Some("environment map"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: to,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, bind, &[]);
    pass.draw_list(0..3, 0..1);
}

const FULL_VS: &str = r#"
struct FullO { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn full_vs(@builtin(vertex_index) i: u32) -> FullO {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return FullO(vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0), p);
}
"#;

/// `SKY_FRAG` mode 1 (v down from straight up).
const MAP: &str = r#"
@group(0) @binding(0) var<uniform> atmo: Atmo;
@group(0) @binding(1) var noise: texture_2d<f32>;
@group(0) @binding(2) var noise_samp: sampler;
fn sky_texel(uv: vec2<f32>, lod: f32) -> vec4<f32> { return textureSampleLevel(noise, noise_samp, uv, lod); }
@group(0) @binding(3) var bare: texture_2d<f32>;
fn map_dir(uv: vec2<f32>) -> vec3<f32> {
    let phi = (uv.x - 0.5) * 2.0 * ATMO_PI;
    let elev = (0.5 - uv.y) * ATMO_PI;
    return vec3<f32>(cos(elev) * sin(phi), sin(elev), -cos(elev) * cos(phi));
}
@fragment fn over_fs(i: FullO) -> @location(0) vec4<f32> {
    let p = textureLoad(bare, vec2<i32>(i.pos.xy), 0);
    var c = atmo.clouds;
    c.off.w *= p.a;
    return vec4<f32>(clouds_over(p.rgb, map_dir(i.uv), atmo.eye.xyz, 2.0 * ATMO_PI / 512.0, c).rgb, 1.0);
}
@fragment fn map_fs(i: FullO) -> @location(0) vec4<f32> {
    let dir = map_dir(i.uv);
    return vec4<f32>(atmosphere_sky(dir, atmo.eye.xyz, 2.0 * ATMO_PI / 512.0, false), 1.0);
}
"#;

const MIP: &str = r#"
@group(0) @binding(0) var above: texture_2d<f32>;
@group(0) @binding(1) var linear: sampler;
@fragment fn mip_fs(i: FullO) -> @location(0) vec4<f32> { return textureSampleLevel(above, linear, i.uv, 0.0); }
@fragment fn picture_fs(i: FullO) -> @location(0) vec4<f32> {
    return vec4<f32>(pow(max(textureSampleLevel(above, linear, i.uv, 0.0).rgb, vec3<f32>(0.0)), vec3<f32>(2.2)), 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u32 = 64;

    /// A camera at height `y`, `pitch` up from level, over a plain sky with
    /// every ray's clouds as thick as they come.
    const VIEW: &str = r#"
struct Eye { at: vec4<f32>, clouds: CloudLayer };
@group(0) @binding(0) var<uniform> eye: Eye;
@group(0) @binding(1) var noise: texture_2d<f32>;
@group(0) @binding(2) var noise_samp: sampler;
fn sky_texel(uv: vec2<f32>, lod: f32) -> vec4<f32> { return textureSampleLevel(noise, noise_samp, uv, lod); }
@fragment fn view_fs(i: FullO) -> @location(0) vec4<f32> {
    let s = vec2<f32>(i.uv.x * 2.0 - 1.0, 1.0 - i.uv.y * 2.0);
    let c = cos(eye.at.w);
    let t = sin(eye.at.w);
    let d = normalize(vec3<f32>(s.x, t + s.y * c, c - s.y * t));
    return clouds_over(vec3<f32>(0.2, 0.4, 0.7), d, eye.at.xyz, 0.02, eye.clouds);
}
"#;

    /// The clouds are seen from below alone: looking down, and from above
    /// them whichever way, the picture is that of a sky without any.
    #[test]
    fn the_back_of_the_clouds_is_never_drawn() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            eprintln!("no adapter: skipped");
            return;
        };
        let (d, q) =
            pollster::block_on(adapter.request_device(&Default::default())).expect("device");
        let q = crate::uploads::Queue::new(&d, q);
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                format!("{CLOUD_WGSL}{CLOUD_SKY_WGSL}{VIEW}{FULL_VS}").into(),
            ),
        });
        let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("full_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("view_fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let noise = crate::hd_env::cloud_noise(&d, &q, &clouds::noise());
        let samp = d.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let shoot = |y: f32, pitch: f32, clouds: bool| -> Vec<u8> {
            let cover = if clouds { 1.0 } else { 0.0 };
            let (height, size) = (clouds::HEIGHT as f32, 1.0 / clouds::SIZE as f32);
            let data: [f32; 24] = [
                [40.0, y, -300.0, pitch],
                [1.0, 0.2, height, size],
                [3.0, 5.0, 0.0, cover],
                [0.5, 0.7, 0.5, 0.2],
                [1.0, 1.0, 1.0, 0.0],
                [0.5, 0.5, 0.6, 0.0],
            ]
            .as_flattened()
            .try_into()
            .expect("six rows");
            let params = d.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 96,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            q.write_buffer(&params, 0, bytemuck::cast_slice(&data));
            let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipe.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&noise),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&samp),
                    },
                ],
            });
            let extent = wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            };
            let out = d.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let buf = d.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(SIZE * SIZE * 4),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut enc = d.create_command_encoder(&Default::default());
            full(
                &mut enc,
                &out.create_view(&Default::default()),
                &pipe,
                &bind,
            );
            enc.copy_texture_to_buffer(
                out.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(SIZE * 4),
                        rows_per_image: Some(SIZE),
                    },
                },
                extent,
            );
            q.submit([enc.finish()]);
            buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            d.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let data = buf.slice(..).get_mapped_range().expect("mapped").to_vec();
            data
        };
        let same = |y: f32, pitch: f32| shoot(y, pitch, true) == shoot(y, pitch, false);
        // (A view 90 degrees high: 60 down, the horizon is out of it.)
        let (down, up) = (-60f32.to_radians(), 60f32.to_radians());
        assert!(!same(100.0, up), "clouds overhead");
        assert!(!same(100.0, 0.0), "clouds over the horizon");
        let height = clouds::HEIGHT as f32;
        for y in [100.0, height - 1.0, height, height + 1.0, 9000.0] {
            assert!(same(y, down), "looking down from {y}");
        }
        for pitch in [down, 0.0, up] {
            assert!(same(height, pitch), "in them, {pitch}");
            assert!(same(9000.0, pitch), "above them, {pitch}");
        }
        // Level: nothing under the horizon, the picture's lower half.
        let half = (SIZE * SIZE * 2) as usize;
        assert_eq!(
            shoot(100.0, 0.0, true)[half..],
            shoot(100.0, 0.0, false)[half..]
        );
        let error = pollster::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }
}
