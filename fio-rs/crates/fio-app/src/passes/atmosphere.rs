//! Advanced's procedural sky on the GPU (`environment.SKY_FRAG`): the
//! atmosphere's daylight, a layer of clouds that drift with the wind and
//! the sun's disc, drawn behind what the opaque world left uncovered; and
//! the same into the environment map ([`EnvPipes`]), its mip levels after
//! it. The light it gives is `fio_app::atmosphere`'s. Classic shows the
//! map's panorama.
//!
//! The clouds drift in Play and stand still in the editor, so that an idle
//! view stays idle.

use fio_app::atmosphere::{Atmosphere, CLOUD_HEIGHT, CLOUD_SIZE, SUN_DISC};

use super::{Build, ScenePass, Stage, Sync, View};

/// The cloud layer's noise, for the sky and for the shadows it casts
/// (`surface.CLOUD_GLSL`), so that a shadow lies under its cloud.
/// `cloud_texel` is the including module's. `cloud`: cover, softness,
/// height, 1 / feature size; `off`: how far it has drifted.
pub const CLOUD_WGSL: &str = r#"
fn cloud_noise_value(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return cloud_texel((i + f + 0.5) / 256.0);
}
fn cloud_cover(n: f32, cloud: vec4<f32>) -> f32 {
    let lo = mix(0.80, 0.22, cloud.x);
    return smoothstep(lo, lo + cloud.y, n);
}
const CLOUD_TURN = mat2x2<f32>(1.6, 1.2, -1.2, 1.6);
fn cloud_density(q: vec2<f32>, cloud: vec4<f32>, off: vec2<f32>) -> f32 {
    var p = q * cloud.w + off;
    var total = 0.0;
    var gain = 0.5;
    for (var i = 0; i < 5; i++) {
        total += gain * cloud_noise_value(p);
        p = CLOUD_TURN * p + vec2<f32>(17.3, 9.1);
        gain *= 0.5;
    }
    return cloud_cover(total / 0.96875, cloud);
}
fn cloud_density_low(q: vec2<f32>, cloud: vec4<f32>, off: vec2<f32>) -> f32 {
    let p = q * cloud.w + off;
    let n = cloud_noise_value(p) * 0.5
          + cloud_noise_value(CLOUD_TURN * p + vec2<f32>(17.3, 9.1)) * 0.25
          + cloud_noise_value(mat2x2<f32>(0.56, 3.92, -3.92, 0.56) * p + vec2<f32>(51.9, 33.4)) * 0.125;
    return cloud_cover(n / 0.875, cloud);
}
"#;

/// `fioAtmosphere` and the clouds before it.
const SKY_WGSL: &str = r#"
struct Atmo {
    // Toward the sun; its light (w: its disc's gain).
    sun_dir: vec4<f32>, sun: vec4<f32>,
    // Turbidity, rayleigh, mie, mie g; the ground's colour.
    air: vec4<f32>, ground: vec4<f32>,
    cloud: vec4<f32>, off: vec4<f32>,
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
fn atmosphere_sky(dir: vec3<f32>, eye: vec3<f32>, disc: bool) -> vec3<f32> {
    var sky = atmosphere(normalize(vec3<f32>(dir.x, max(dir.y, 0.0), dir.z)));
    let c = dot(dir, atmo.sun_dir.xyz);
    let sun = atmo.sun.rgb;
    var cover = 0.0;
    if (dir.y > 0.004 && atmo.cloud.x > 0.0) {
        let q = eye.xz + dir.xz * (atmo.cloud.z / (dir.y + 0.07));
        let dens = cloud_density(q, atmo.cloud, atmo.off.xy);
        if (dens > 0.002) {
            // How much cloud lies between this one and the sun.
            let sunward = normalize(atmo.sun_dir.xz + vec2<f32>(1.0e-5)) * (0.22 / atmo.cloud.w);
            let behind = cloud_density_low(q + sunward, atmo.cloud, atmo.off.xy) * 0.6
                       + cloud_density_low(q + sunward * 2.3, atmo.cloud, atmo.off.xy) * 0.4;
            let lit = exp(-1.9 * behind) * (1.0 - 0.5 * dens);
            let grey = vec3<f32>(dot(sky, vec3<f32>(0.2126, 0.7152, 0.0722)));
            let shade = mix(sky, grey, 0.55) * 0.62 + sun * 0.035;
            let bright = sun * 0.34 + mix(sky, grey, 0.4) * 0.55;
            var cloud = mix(shade, bright, lit);
            // The thin edge of a cloud in front of the sun glows.
            cloud += sun * pow(max(c, 0.0), 48.0) * (1.0 - dens) * 0.55;
            cover = dens * smoothstep(0.004, 0.16, dir.y);
            sky = mix(sky, cloud, cover);
        }
    }
    if (disc) {
        sky += sun * atmo.sun.w * smoothstep(0.99972, 0.99990, c) * (1.0 - cover) * step(0.0, dir.y);
    }
    return mix(sky, atmo.ground.rgb, 1.0 - smoothstep(-0.12, 0.0, dir.y));
}
"#;

/// `Atmo`, at `time` seconds.
fn rows(a: &Atmosphere, time: f64, eye: [f64; 3]) -> [f32; 28] {
    let [x, z] = a.drift(time);
    let (d, s, g) = (a.sun_dir, a.sun_rgb, a.ground);
    [
        [d[0], d[1], d[2], 0.0],
        [s[0], s[1], s[2], SUN_DISC],
        [a.turbidity, a.rayleigh, a.mie, a.mie_g],
        [g[0], g[1], g[2], 0.0],
        cloud(a),
        [x, z, 0.0, 0.0],
        [eye[0], eye[1], eye[2], 0.0],
    ]
    .as_flattened()
    .iter()
    .map(|v| *v as f32)
    .collect::<Vec<_>>()
    .try_into()
    .expect("seven rows")
}

fn cloud(a: &Atmosphere) -> [f64; 4] {
    [
        a.cloud_cover,
        a.cloud_softness,
        CLOUD_HEIGHT,
        1.0 / CLOUD_SIZE,
    ]
}

/// The view's rows for the clouds' shadows (`U.cloud`, `U.cloud_off`: z
/// how dark they are, 0 none).
pub fn shadow_rows(a: Option<&Atmosphere>, strength: f64, time: f64) -> [f32; 8] {
    let Some(a) = a else { return [0.0; 8] };
    let [x, z] = a.drift(time);
    let c = cloud(a);
    let dark = if a.cloud_cover > 0.0 {
        a.cloud_shadows * strength
    } else {
        0.0
    };
    [c[0], c[1], c[2], c[3], x, z, dark, 0.0].map(|v| v as f32)
}

fn uniform(d: &wgpu::Device) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("atmosphere"),
        size: 28 * 4,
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
    seen: Option<[f32; 28]>,
    on: bool,
    version: u64,
}

struct Made {
    pipe: crate::later::RenderPipeline,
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
        let module = b.module(
            "atmosphere",
            &format!("@group(3) @binding(0) var<uniform> atmo: Atmo;\n{SKY_WGSL}{DRAW}"),
        );
        let pipe = d.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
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
        });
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
            s.uploaded += 28 * 4;
        }
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Sky]
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let Some(made) = self.made.as_ref().filter(|_| self.on && view.hd) else {
            return;
        };
        pass.set_pipeline(&made.pipe);
        pass.set_bind_group(3, &made.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

const DRAW: &str = r#"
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
    return vec4<f32>(atmosphere_sky(normalize(i.dir), u.cam.xyz, true), 1.0);
}
"#;

/// Draws the sky into the environment map, and any map's mip levels.
pub struct EnvPipes {
    sky: crate::later::RenderPipeline,
    mip: crate::later::RenderPipeline,
    picture: crate::later::RenderPipeline,
    sky_layout: wgpu::BindGroupLayout,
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
                ..Default::default()
            })
        };
        EnvPipes {
            sky: pipe(
                format!("{MAP}{CLOUD_WGSL}{SKY_WGSL}"),
                "map_fs",
                &sky_layout,
            ),
            mip: pipe(MIP.to_string(), "mip_fs", &mip_layout),
            picture: pipe(MIP.to_string(), "picture_fs", &mip_layout),
            sky_layout,
            mip_layout,
            params: uniform(d),
            noise_samp: sampler(wgpu::AddressMode::Repeat),
            linear: sampler(wgpu::AddressMode::ClampToEdge),
        }
    }

    /// The sky `a` at `time`, seen from `eye`, into `map` and its levels.
    pub fn draw(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        map: &wgpu::Texture,
        noise: &wgpu::TextureView,
        a: &Atmosphere,
        time: f64,
        eye: [f64; 3],
    ) {
        q.write_buffer(&self.params, 0, bytemuck::cast_slice(&rows(a, time, eye)));
        let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("environment map"),
            layout: &self.sky_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(noise),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.noise_samp),
                },
            ],
        });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("environment map"),
        });
        full(&mut enc, &level(map, 0), &self.sky, &bind);
        self.levels(d, &mut enc, map);
        q.submit([enc.finish()]);
    }

    /// The display picture `from` as linear light into `map` and its levels
    /// (`SKY_FRAG`'s mode 2).
    pub fn draw_picture(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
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
    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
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
    pass.draw(0..3, 0..1);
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
fn cloud_texel(uv: vec2<f32>) -> f32 { return textureSampleLevel(noise, noise_samp, uv, 0.0).r; }
@fragment fn map_fs(i: FullO) -> @location(0) vec4<f32> {
    let phi = (i.uv.x - 0.5) * 2.0 * ATMO_PI;
    let elev = (0.5 - i.uv.y) * ATMO_PI;
    let dir = vec3<f32>(cos(elev) * sin(phi), sin(elev), -cos(elev) * cos(phi));
    return vec4<f32>(atmosphere_sky(dir, atmo.eye.xyz, false), 1.0);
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
