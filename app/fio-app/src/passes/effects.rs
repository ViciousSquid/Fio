//! The Effects pass (`renderer/forward/passes.py::draw_effects_instanced`;
//! Advanced's `hd_high/passes.py` is the same) and the scorch decals
//! (`renderer/forward/decals.py::draw_decals`, the IMAGE kind).
//!
//! In Python's order: the scorch decals on the opaque world ([`Stage::Decals`]),
//! then the FIRE / ORB / CUSTOM animations as billboards and the EXPLOSION
//! fireballs from their sprite sheet ([`Stage::Effects`]), then over a copy
//! of the frame so far the explosions' and the fires' heat haze, and the
//! particle emitters ([`Stage::Haze`]); the sprites follow.
//!
//! The rows are made by `fio_app::effects` (only when an Effect starts,
//! stops or moves, or the eye moves: the back-to-front order) and uploaded
//! here when their version moves; the shaders take the playback position
//! from the clock (`uTime`), as Python's do.
//!
//! Shaders: `effect.vert/frag`, `particle.vert/frag`,
//! `explosion_haze.vert/frag`, `heat_haze.vert/frag`, `decal.vert/frag` and,
//! for the fires, `sprite.vert/frag` (`engine/shaders.py`), in WGSL. The
//! soft edges and the decals read a copy of the opaque scene's depth, the
//! haze a copy of the frame; Advanced converts each classic program's
//! output from a display colour to scene light (`hdr.classic_source`).

use fio_app::drawn::Draw as _;
use fio_app::effects::{DecalInstance, FireInstance, DECAL_IMAGE};
use fio_app::graphics::Knob;
use fio_app::trails::{TrailRow, TRAIL_FLOATS};
use fio_sim::effect_render::{
    EXPLOSION_FLOATS, HAZE_FLOATS, PARTICLES_PER_EMITTER, PARTICLE_FLOATS, PARTICLE_PRESETS,
};

use super::{Both, Build, EffectShare, Read, Reads, ScenePass, Sides, Stage, Sync, View};

/// A GPU buffer grown to fit, uploaded when its version moves.
struct Rows {
    buf: wgpu::Buffer,
    usage: wgpu::BufferUsages,
    count: u32,
    seen: Option<u64>,
}

impl Rows {
    fn new(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages) -> Rows {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Rows {
            buf: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 256,
                usage,
                mapped_at_creation: false,
            }),
            usage,
            count: 0,
            seen: None,
        }
    }

    /// Upload `data` (`count` rows) when `version` moved; the bytes sent.
    fn sync(&mut self, s: &Sync<'_>, version: u64, data: &[u8], count: usize) -> (usize, bool) {
        if self.seen == Some(version) {
            return (0, false);
        }
        self.seen = Some(version);
        let mut grown = false;
        if data.len() as u64 > self.buf.size() {
            self.buf = s.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("effects"),
                size: (data.len() as u64).next_power_of_two(),
                usage: self.usage,
                mapped_at_creation: false,
            });
            grown = true;
        }
        if !data.is_empty() {
            s.queue.write_buffer(&self.buf, 0, data);
        }
        self.count = count as u32;
        (data.len(), grown)
    }
}

/// One animation's frames, as a texture array, and its bind group.
struct Anim {
    bind: wgpu::BindGroup,
}

/// A flyer's haze: a ribbon of 24 pieces, and a patch for one seen end on.
const TRAIL_VERTICES: u32 = 2 * 25 + 6;

struct Pipes {
    fire: crate::later::RenderPipeline,
    explosion: crate::later::RenderPipeline,
    explosion_haze: crate::later::RenderPipeline,
    heat_haze: crate::later::RenderPipeline,
    trail: crate::later::RenderPipeline,
    particle: crate::later::RenderPipeline,
    decal: crate::later::RenderPipeline,
    /// Additive wet reflection/specular response, rendered after the stain.
    blood_gloss: crate::later::RenderPipeline,
    /// Blood in the air.
    drop: crate::later::RenderPipeline,
}

/// What Settings > Advanced has these draw.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    haze: bool,
    /// (Blood is always drawn.)
    scorches: bool,
    /// Of each emitter's particles, how many.
    particles: u32,
}

pub struct Effects {
    drawn: Drawn,
    device: wgpu::Device,
    queue: crate::uploads::Queue,
    pipes: Both<Pipes>,
    fx_layout: wgpu::BindGroupLayout,
    fire_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    ubuf: wgpu::Buffer,
    sheet: wgpu::TextureView,
    scorch: wgpu::TextureView,
    blood_albedo: wgpu::TextureView,
    blood_normal: wgpu::TextureView,
    blood_material: wgpu::TextureView,
    sheet_set: bool,
    scorch_set: bool,
    blood_set: bool,
    anims: Vec<Anim>,
    fires: Rows,
    fire_runs: Vec<(usize, u32, u32)>,
    explosions: Rows,
    explosion_haze: bool,
    hazes: Rows,
    trails: Rows,
    particles: Rows,
    decals: Rows,
    drops: Rows,
    time: f32,
    animating: bool,
    /// The group 3 bind group, and the particle buffer generation it was
    /// made for.
    fx_bind: Option<(u64, wgpu::BindGroup)>,
    particle_gen: u64,
    /// A version that moves with anything drawn.
    version: u64,
    /// The animations, for the water's reflections.
    share: std::sync::Arc<std::sync::Mutex<EffectShare>>,
}

/// What the fx uniform holds besides the presets: `(time, proj00, proj11,
/// 0)`, `(near, far, width, height)` and `Camera::cut_depth`.
const FX_HEAD: usize = 12;
const FX_FLOATS: usize = FX_HEAD + 42 * 4;

fn one_pixel(b: &Build<'_>, label: &str) -> wgpu::TextureView {
    let tex = b.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    b.queue.write_texture(
        tex.as_image_copy(),
        &[0, 0, 0, 0],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    tex.create_view(&Default::default())
}

fn one_pixel_array(b: &Build<'_>, label: &str) -> wgpu::TextureView {
    // Keep every wall/floor layer addressable before material assets load.
    let tex = b.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 14,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    b.queue.write_texture(
        tex.as_image_copy(),
        &[0; 56],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 14,
        },
    );
    tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// An image as a texture (array of `layers` frames, top row first), with
/// its mip chain made on the CPU (box filter), as GL's glGenerateMipmap.
pub(super) fn upload(
    device: &wgpu::Device,
    queue: &crate::uploads::Queue,
    size: (u32, u32),
    layers: &[&[u8]],
    _srgb: bool,
    array: bool,
) -> wgpu::TextureView {
    // (As many frames as the card has layers for: `card::Classic`.)
    let most = device.limits().max_texture_array_layers as usize;
    let layers = &layers[..layers.len().min(most)];
    let levels = 32 - size.0.max(size.1).max(1).leading_zeros();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("effects image"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: layers.len() as u32,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (layer, rgba) in layers.iter().enumerate() {
        let mut level: Vec<u8> = rgba.to_vec();
        let (mut w, mut h) = size;
        for mip in 0..levels {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: mip,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &level,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            if mip + 1 == levels {
                break;
            }
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let mut next = vec![0u8; (nw * nh * 4) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    for c in 0..4 {
                        let at = |xx: u32, yy: u32| {
                            level[((yy.min(h - 1) * w + xx.min(w - 1)) * 4 + c) as usize] as u32
                        };
                        let s = at(2 * x, 2 * y)
                            + at(2 * x + 1, 2 * y)
                            + at(2 * x, 2 * y + 1)
                            + at(2 * x + 1, 2 * y + 1);
                        next[((y * nw + x) * 4 + c) as usize] = ((s + 2) / 4) as u8;
                    }
                }
            }
            level = next;
            (w, h) = (nw, nh);
        }
    }
    tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(if array {
            wgpu::TextureViewDimension::D2Array
        } else {
            wgpu::TextureViewDimension::D2
        }),
        ..Default::default()
    })
}

impl Pipes {
    fn new(
        b: &Build<'_>,
        fx_layout: &wgpu::BindGroupLayout,
        fire_layout: &wgpu::BindGroupLayout,
    ) -> Pipes {
        let d = b.device;
        let module = b.module("effects", SHADER);
        let fire_module = b.module("effect frames", FIRE_SHADER);
        let fx = b.layout("effects", &[fx_layout]);
        let fires = b.layout("effect frames", &[fire_layout]);
        let blend = |src: wgpu::BlendFactor, dst: wgpu::BlendFactor| wgpu::BlendComponent {
            src_factor: src,
            dst_factor: dst,
            operation: wgpu::BlendOperation::Add,
        };
        use wgpu::BlendFactor as F;
        let alpha = wgpu::BlendState::ALPHA_BLENDING;
        let premultiplied = wgpu::BlendState {
            color: blend(F::One, F::OneMinusSrcAlpha),
            alpha: blend(F::One, F::OneMinusSrcAlpha),
        };
        let colour_only = wgpu::BlendState {
            color: blend(F::SrcAlpha, F::OneMinusSrcAlpha),
            alpha: blend(F::Zero, F::One),
        };
        let stain = wgpu::BlendState {
            // Tints the surface as it was before any mark (the frame's copy),
            // so that marks upon marks go to the mark's own colour, not black.
            color: blend(F::One, F::OneMinusSrcAlpha),
            alpha: blend(F::Zero, F::One),
        };
        // Wet highlights are additive in colour and leave scene alpha intact.
        let additive = wgpu::BlendState {
            color: blend(F::One, F::One),
            alpha: blend(F::Zero, F::One),
        };
        let inst =
            |stride: usize, attrs: &'static [wgpu::VertexAttribute]| wgpu::VertexBufferLayout {
                array_stride: stride as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: attrs,
            };
        const FIRE_ATTRS: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Uint32];
        const EXPLOSION_ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4];
        const DROP_ATTRS: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        const HAZE_ATTRS: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2];
        const TRAIL_ATTRS: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
            4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4
        ];
        const DECAL_ATTRS: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
            4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4
        ];
        struct P<'a> {
            module: &'a crate::later::ShaderModule,
            layout: &'a wgpu::PipelineLayout,
            vs: &'a str,
            fs: &'a str,
            buffers: Vec<Option<wgpu::VertexBufferLayout<'a>>>,
            blend: wgpu::BlendState,
            strip: bool,
            cull: Option<wgpu::Face>,
            depth: Option<wgpu::CompareFunction>,
        }
        let pipe = |p: P<'_>| {
            d.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("effects"),
                layout: Some(p.layout),
                vertex: crate::later::VertexState {
                    module: p.module,
                    entry_point: Some(p.vs),
                    compilation_options: Default::default(),
                    buffers: &p.buffers,
                },
                fragment: Some(crate::later::FragmentState {
                    module: p.module,
                    entry_point: Some(&b.fs(p.fs)),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: b.format,
                        blend: Some(p.blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: if p.strip {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    cull_mode: p.cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    depth_compare: Some(p.depth.unwrap_or(wgpu::CompareFunction::Always)),
                    ..b.depth(false)
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let less = Some(wgpu::CompareFunction::Less);
        let lequal = Some(wgpu::CompareFunction::LessEqual);
        Pipes {
            fire: pipe(P {
                module: &fire_module,
                layout: &fires,
                vs: "fire_vs",
                fs: "fire_fs",
                buffers: vec![Some(inst(24, &FIRE_ATTRS))],
                blend: alpha,
                strip: true,
                cull: None,
                depth: less,
            }),
            explosion: pipe(P {
                module: &module,
                layout: &fx,
                vs: "explosion_vs",
                fs: "explosion_fs",
                buffers: vec![Some(inst(64, &EXPLOSION_ATTRS))],
                blend: alpha,
                strip: true,
                cull: None,
                depth: lequal,
            }),
            explosion_haze: pipe(P {
                module: &module,
                layout: &fx,
                vs: "explosion_haze_vs",
                fs: "explosion_haze_fs",
                buffers: vec![Some(inst(64, &EXPLOSION_ATTRS))],
                blend: colour_only,
                strip: true,
                cull: None,
                depth: lequal,
            }),
            heat_haze: pipe(P {
                module: &module,
                layout: &fx,
                vs: "heat_haze_vs",
                fs: "heat_haze_fs",
                buffers: vec![Some(inst(24, &HAZE_ATTRS))],
                blend: colour_only,
                strip: true,
                cull: None,
                depth: lequal,
            }),
            trail: pipe(P {
                module: &module,
                layout: &fx,
                vs: "trail_vs",
                fs: "trail_fs",
                buffers: vec![Some(inst(4 * TRAIL_FLOATS, &TRAIL_ATTRS))],
                blend: colour_only,
                strip: true,
                cull: None,
                depth: lequal,
            }),
            particle: pipe(P {
                module: &module,
                layout: &fx,
                vs: "particle_vs",
                fs: "particle_fs",
                buffers: vec![],
                blend: premultiplied,
                strip: true,
                cull: None,
                depth: lequal,
            }),
            drop: pipe(P {
                module: &module,
                layout: &fx,
                vs: "drop_vs",
                fs: "drop_fs",
                buffers: vec![Some(inst(32, &DROP_ATTRS))],
                blend: alpha,
                strip: true,
                cull: None,
                depth: less,
            }),
            decal: pipe(P {
                module: &module,
                layout: &fx,
                vs: "decal_vs",
                fs: "decal_fs",
                buffers: vec![Some(inst(144, &DECAL_ATTRS))],
                blend: stain,
                strip: false,
                cull: Some(wgpu::Face::Front),
                depth: None,
            }),
            blood_gloss: pipe(P {
                module: &module,
                layout: &fx,
                vs: "decal_vs",
                fs: "blood_spec_fs",
                buffers: vec![Some(inst(144, &DECAL_ATTRS))],
                blend: additive,
                strip: false,
                cull: Some(wgpu::Face::Front),
                depth: None,
            }),
        }
    }
}

impl Effects {
    pub fn new(b: &Build<'_>, share: std::sync::Arc<std::sync::Mutex<EffectShare>>) -> Effects {
        let d = b.device;
        let tex = |binding: u32,
                   sample_type: wgpu::TextureSampleType,
                   dim: wgpu::TextureViewDimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: dim,
                multisampled: false,
            },
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let fx_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex(1, float, wgpu::TextureViewDimension::D2),
                tex(2, float, wgpu::TextureViewDimension::D2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(4, float, wgpu::TextureViewDimension::D2Array),
                tex(5, float, wgpu::TextureViewDimension::D2Array),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex(7, float, wgpu::TextureViewDimension::D2Array),
            ],
        });
        let fire_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effect frames"),
            entries: &[
                tex(0, float, wgpu::TextureViewDimension::D2Array),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("effects"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let storage = wgpu::BufferUsages::STORAGE;
        let vertex = wgpu::BufferUsages::VERTEX;
        Effects {
            drawn: Drawn {
                haze: true,
                scorches: true,
                particles: PARTICLES_PER_EMITTER,
            },
            device: wgpu::Device::clone(d),
            queue: b.queue.clone(),
            pipes: Both::new(Pipes::new(b, &fx_layout, &fire_layout)),
            fx_layout,
            fire_layout,
            sampler,
            ubuf: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("effects"),
                size: (FX_FLOATS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sheet: one_pixel(b, "explosion sheet"),
            scorch: one_pixel(b, "scorch"),
            blood_albedo: one_pixel_array(b, "blood albedo array"),
            blood_normal: one_pixel_array(b, "blood normal array"),
            blood_material: one_pixel_array(b, "blood packed material array"),
            sheet_set: false,
            scorch_set: false,
            blood_set: false,
            anims: Vec::new(),
            fires: Rows::new(d, "fires", vertex),
            fire_runs: Vec::new(),
            explosions: Rows::new(d, "explosions", vertex),
            explosion_haze: false,
            hazes: Rows::new(d, "hazes", vertex),
            trails: Rows::new(d, "trails", vertex),
            particles: Rows::new(d, "particles", storage),
            decals: Rows::new(d, "decals", vertex),
            drops: Rows::new(d, "drops of blood", vertex),
            time: 0.0,
            animating: false,
            fx_bind: None,
            particle_gen: 0,
            version: 0,
            share,
        }
    }
}

impl ScenePass for Effects {
    fn name(&self) -> &'static str {
        "effects"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        let made = b.map(|b| Pipes::new(b, &self.fx_layout, &self.fire_layout));
        self.pipes.set_advanced(made);
    }

    fn in_probes(&self) -> bool {
        false
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let fx = &s.scene.effects;
        // What Settings > Advanced leaves out is not uploaded either.
        let g = &s.scene.graphics;
        let drawn = Drawn {
            haze: g.on(Knob::HeatHaze),
            scorches: g.on(Knob::Decals),
            particles: (PARTICLES_PER_EMITTER as f32 * g.get(Knob::Particles) / 100.0) as u32,
        };
        let mut moved = false;
        if self.drawn != drawn {
            self.drawn = drawn;
            for rows in [
                &mut self.hazes,
                &mut self.trails,
                &mut self.particles,
                &mut self.decals,
            ] {
                rows.seen = None;
            }
            moved = true;
        }
        let hazes = if drawn.haze { &fx.hazes[..] } else { &[] };
        let trails = if drawn.haze { &fx.trails.rows[..] } else { &[] };
        let particles = if drawn.particles > 0 {
            &fx.particles[..]
        } else {
            &[]
        };
        let blood: Vec<DecalInstance>;
        let decals = if drawn.scorches {
            &fx.decals[..]
        } else {
            let is_blood = |d: &&DecalInstance| d.params[2] != DECAL_IMAGE;
            blood = fx.decals.iter().filter(is_blood).copied().collect();
            &blood[..]
        };
        // The images, once each.
        if !self.sheet_set {
            if let Some(img) = &fx.sheet {
                self.sheet = upload(s.device, s.queue, img.size, &[&img.rgba], true, false);
                self.sheet_set = true;
                self.fx_bind = None;
                s.uploaded += img.rgba.len();
            }
        }
        if !self.scorch_set && drawn.scorches {
            if let Some(img) = &fx.scorch_image {
                self.scorch = upload(s.device, s.queue, img.size, &[&img.rgba], true, false);
                self.scorch_set = true;
                self.fx_bind = None;
                s.uploaded += img.rgba.len();
            }
        }
        // (The drops in the air wear it too.)
        if !self.blood_set {
            if let Some(images) = &fx.blood_images {
                let a: Vec<&[u8]> = images.albedo.iter().map(Vec::as_slice).collect();
                let n: Vec<&[u8]> = images.normal.iter().map(Vec::as_slice).collect();
                let m: Vec<&[u8]> = images.material.iter().map(Vec::as_slice).collect();
                self.blood_albedo = upload(s.device, s.queue, images.size, &a, true, true);
                self.blood_normal = upload(s.device, s.queue, images.size, &n, false, true);
                self.blood_material = upload(s.device, s.queue, images.size, &m, false, true);
                self.blood_set = true;
                self.fx_bind = None;
                s.uploaded += images.albedo.iter().map(Vec::len).sum::<usize>();
                s.uploaded += images.normal.iter().map(Vec::len).sum::<usize>();
                s.uploaded += images.material.iter().map(Vec::len).sum::<usize>();
            }
        }
        while self.anims.len() < fx.anims.len() {
            let a = &fx.anims[self.anims.len()];
            let frames: Vec<&[u8]> = a.frames.iter().map(Vec::as_slice).collect();
            let view = upload(s.device, s.queue, a.size, &frames, true, true);
            let bind = s.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("effect frames"),
                layout: &self.fire_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            s.uploaded += frames.iter().map(|f| f.len()).sum::<usize>();
            self.share.lock().expect("effect share").anims.push(view);
            self.anims.push(Anim { bind });
            moved = true;
        }
        let (n, _) = self.fires.sync(
            s,
            fx.fires_version,
            bytemuck::cast_slice::<FireInstance, u8>(&fx.fires),
            fx.fires.len(),
        );
        if self.fire_runs != fx.fire_runs {
            self.fire_runs = fx.fire_runs.clone();
        }
        s.uploaded += n;
        let (n, _) = self.explosions.sync(
            s,
            fx.explosions_version,
            bytemuck::cast_slice::<[f32; EXPLOSION_FLOATS], u8>(&fx.explosions),
            fx.explosions.len(),
        );
        s.uploaded += n;
        self.explosion_haze =
            drawn.haze && fx.explosions.iter().any(|r| r[11] > 0.5 && r[9] <= 0.5);
        let (n, _) = self.hazes.sync(
            s,
            fx.hazes_version,
            bytemuck::cast_slice::<[f32; HAZE_FLOATS], u8>(hazes),
            hazes.len(),
        );
        s.uploaded += n;
        let (n, _) = self.trails.sync(
            s,
            fx.trails.version,
            bytemuck::cast_slice::<TrailRow, u8>(trails),
            trails.len(),
        );
        s.uploaded += n;
        let (n, grown) = self.particles.sync(
            s,
            fx.particles_version,
            bytemuck::cast_slice::<[f32; PARTICLE_FLOATS], u8>(particles),
            particles.len(),
        );
        s.uploaded += n;
        if grown {
            self.particle_gen += 1;
        }
        let (n, _) = self.decals.sync(
            s,
            fx.decals_version,
            bytemuck::cast_slice::<DecalInstance, u8>(decals),
            decals.len(),
        );
        s.uploaded += n;
        moved |= n > 0;
        let (n, _) = self.drops.sync(
            s,
            fx.drops_version,
            bytemuck::cast_slice::<[f32; 8], u8>(&fx.drops),
            fx.drops.len(),
        );
        s.uploaded += n;
        if self.time != fx.time || self.animating != fx.animating {
            self.time = fx.time;
            self.animating = fx.animating;
        }
        if moved {
            self.version += 1;
        }
    }

    fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            self.version,
            self.fires.seen,
            self.explosions.seen,
            self.hazes.seen,
            self.trails.seen,
            self.particles.seen,
            self.decals.seen,
            self.drops.seen,
        )
            .hash(&mut h);
        (
            self.sheet_set,
            self.scorch_set,
            self.blood_set,
            self.anims.len(),
        )
            .hash(&mut h);
        if self.animating {
            self.time.to_bits().hash(&mut h);
        }
        h.finish()
    }

    /// The opaque depth for the decals, the fireballs' and the particles'
    /// soft edges (taken before the decals, as Python's
    /// `_capture_scene_depth`); the frame before the heat haze.
    fn reads(&self, r: &mut Reads, _sides: &Sides) {
        if self.explosions.count > 0 || self.particles.count > 0 {
            r.before(Stage::Decals, Read::DEPTH);
        }
        if self.decals.count > 0 {
            r.before(Stage::Decals, Read::DEPTH | Read::COLOUR);
        }
        if self.hazes.count > 0 || (self.explosions.count > 0 && self.explosion_haze) {
            r.before(Stage::Haze, Read::COLOUR);
        }
        if self.trails.count > 0 || self.drops.count > 0 {
            r.before(Stage::Translucent, Read::COLOUR);
        }
    }

    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        // Only what reads the frame uses the uniform and group 3.
        let mut r = Reads::default();
        self.reads(&mut r, &view.sides);
        if r == Reads::default() {
            return;
        }
        // The uniform: the clock, the projection's scale and planes, the
        // view's size, the particle presets.
        let aspect = view.size[0] as f32 / view.size[1].max(1) as f32;
        let t = (view.cam.fov_y.to_radians() / 2.0).tan();
        let mut u = vec![
            self.time,
            1.0 / (t * aspect),
            1.0 / t,
            0.0,
            view.cam.near,
            view.far,
            view.size[0] as f32,
            view.size[1] as f32,
        ];
        u.extend(view.cam.cut_depth(aspect, view.far));
        for preset in PARTICLE_PRESETS.iter() {
            for v in preset {
                u.extend_from_slice(v);
            }
        }
        debug_assert_eq!(u.len(), FX_FLOATS);
        self.queue
            .write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u));
        let key = self.particle_gen;
        if matches!(&self.fx_bind, Some((k, _)) if *k == key) {
            return;
        }
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effects"),
            layout: &self.fx_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.sheet),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.scorch),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.blood_albedo),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.blood_normal),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.particles.buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&self.blood_material),
                },
            ],
        });
        self.fx_bind = Some((key, bind));
    }

    fn stages(&self) -> &'static [Stage] {
        &[
            Stage::Decals,
            Stage::Effects,
            Stage::Haze,
            Stage::Translucent,
        ]
    }

    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let p = self.pipes.of(view.hd);
        let fx = self
            .fx_bind
            .as_ref()
            .filter(|(k, _)| *k == self.particle_gen)
            .map(|(_, b)| b);
        match stage {
            Stage::Decals => {
                if let (Some(fx), true) = (fx, self.decals.count > 0) {
                    pass.set_bind_group(3, fx, &[]);
                    pass.set_vertex_buffer(0, self.decals.buf.slice(..));
                    pass.set_pipeline(&p.decal);
                    pass.draw_list(0..36, 0..self.decals.count);
                    if self.blood_set {
                        pass.set_pipeline(&p.blood_gloss);
                        pass.draw_list(0..36, 0..self.decals.count);
                    }
                }
            }
            Stage::Effects => {
                // The animations, back to front, one draw a run of one
                // animation.
                if self.fires.count > 0 {
                    pass.set_pipeline(&p.fire);
                    pass.set_vertex_buffer(0, self.fires.buf.slice(..));
                    for &(anim, first, count) in &self.fire_runs {
                        let Some(a) = self.anims.get(anim) else {
                            continue;
                        };
                        if first + count > self.fires.count {
                            continue;
                        }
                        pass.set_bind_group(3, &a.bind, &[]);
                        pass.draw_strip(0..4, first..first + count);
                    }
                }
                if let (Some(fx), true) = (fx, self.explosions.count > 0) {
                    pass.set_pipeline(&p.explosion);
                    pass.set_bind_group(3, fx, &[]);
                    pass.set_vertex_buffer(0, self.explosions.buf.slice(..));
                    pass.draw_strip(0..4, 0..self.explosions.count);
                }
            }
            // After the sprites, which it pulls out of shape. Then blood in
            // the air, in front of whose it flies.
            Stage::Translucent => {
                if let (Some(fx), true) = (fx, self.trails.count > 0) {
                    pass.set_pipeline(&p.trail);
                    pass.set_bind_group(3, fx, &[]);
                    pass.set_vertex_buffer(0, self.trails.buf.slice(..));
                    pass.draw_strip(0..TRAIL_VERTICES, 0..self.trails.count);
                }
                if let (Some(fx), true) = (fx, self.drops.count > 0) {
                    pass.set_pipeline(&p.drop);
                    pass.set_bind_group(3, fx, &[]);
                    pass.set_vertex_buffer(0, self.drops.buf.slice(..));
                    pass.draw_strip(0..4, 0..self.drops.count);
                }
            }
            Stage::Haze => {
                let Some(fx) = fx else { return };
                pass.set_bind_group(3, fx, &[]);
                if self.explosions.count > 0 && self.explosion_haze {
                    pass.set_pipeline(&p.explosion_haze);
                    pass.set_vertex_buffer(0, self.explosions.buf.slice(..));
                    pass.draw_strip(0..4, 0..self.explosions.count);
                }
                if self.hazes.count > 0 {
                    pass.set_pipeline(&p.heat_haze);
                    pass.set_vertex_buffer(0, self.hazes.buf.slice(..));
                    pass.draw_strip(0..4, 0..self.hazes.count);
                }
                if self.particles.count > 0 {
                    pass.set_pipeline(&p.particle);
                    if self.drawn.particles == PARTICLES_PER_EMITTER {
                        pass.draw_strip(0..4, 0..self.particles.count * PARTICLES_PER_EMITTER);
                    } else {
                        // Each emitter's first ones: they are strewn alike.
                        for e in 0..self.particles.count {
                            let first = e * PARTICLES_PER_EMITTER;
                            pass.draw_strip(0..4, first..first + self.drawn.particles);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

const SHADER: &str = r#"
// ---- The Effects pass (passes/effects.rs) ----
struct FX { a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, presets: array<vec4<f32>, 42> };
@group(3) @binding(0) var<uniform> fx: FX;
@group(3) @binding(1) var sheet: texture_2d<f32>;
@group(3) @binding(2) var scorch: texture_2d<f32>;
@group(3) @binding(3) var fxsamp: sampler;
@group(3) @binding(4) var blood_albedo: texture_2d_array<f32>;
@group(3) @binding(5) var blood_normal: texture_2d_array<f32>;
@group(3) @binding(7) var blood_material: texture_2d_array<f32>;
struct PRow { pos_seed: vec4<f32>, emit: vec4<f32>, extent: vec4<f32>, tint: vec4<f32>, light: vec4<f32> };
@group(3) @binding(6) var<storage, read> prows: array<PRow>;

const TIME_WRAP: f32 = 4096.0;
const PREVIEW_T: f32 = 0.558823529;
const SHEET_COLUMNS: f32 = 5.0;
const FRAME_COUNT: f32 = 17.0;
const CELL: vec2<f32> = vec2<f32>(0.2, 0.2);
const SHEET_TOP: f32 = 0.1;
const TAU: f32 = 6.28318530718;
const FPI: f32 = 3.14159265359;

fn cam_forward() -> vec3<f32> { return cross(u.up.xyz, u.right.xyz); }
// View depth (distance along the view) of the depth-buffer value `d` at `uv`.
fn linear_depth(d: f32, uv: vec2<f32>) -> f32 {
    let n = fx.b.x;
    let f = fx.b.y;
    if (fx.c.w != 0.0) {
        // A mirror's or a portal's view, cut at the glass (`cut_depth`).
        let below = d - (fx.c.x * (uv.x * 2.0 - 1.0) + fx.c.y * (1.0 - uv.y * 2.0) + fx.c.z);
        let t = fx.c.w / below;
        return select(f, min(t, f), t > 0.0 && d < 1.0);
    }
    return n * f / (f + d * (n - f));
}
fn scene_depth_at(p: vec4<f32>) -> f32 {
    let dims = vec2<i32>(textureDimensions(frame_depth));
    let q = clamp(vec2<i32>(p.xy), vec2<i32>(0), dims - vec2<i32>(1));
    return textureLoad(frame_depth, q, 0);
}
fn fog_mix(c: vec3<f32>, wp: vec3<f32>) -> vec3<f32> { return mix(c, u.fog_col.rgb, fog_amount(wp)); }
// hdr.fioSceneToDisplay on the HDR frame's linear light: the display
// colour it is shown as (the compose pass's curve at the exposure).
fn scene_to_display(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0)) * u.hd.x;
    let t = clamp(x * (vec3<f32>(1.0) + x / 16.0) / (vec3<f32>(1.0) + x), vec3<f32>(0.0), vec3<f32>(1.0));
    return pow(t, vec3<f32>(1.0 / 2.2));
}

// ---- EXPLOSION: effect.vert / effect.frag ----
struct ExO {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) wp: vec3<f32>,
    @location(2) depth: f32,
    @location(3) soft: f32,
    @location(4) t: f32,
    @location(5) colour: vec3<f32>,
    @location(6) intensity: f32,
};
fn explosion_t(pos_start: vec4<f32>, size: vec4<f32>, info: vec4<f32>) -> f32 {
    let lifetime = max(size.w, 0.001);
    if (info.y > 0.5) { return PREVIEW_T; }
    var elapsed = fx.a.x - pos_start.w;
    if (elapsed < 0.0) { elapsed += TIME_WRAP; }
    let skip = clamp(info.z, 0.0, 0.9);
    return skip + (1.0 - skip) * clamp(elapsed / lifetime, 0.0, 1.0);
}
@vertex fn explosion_vs(@builtin(vertex_index) vi: u32, @location(0) pos_start: vec4<f32>, @location(1) size: vec4<f32>,
                        @location(2) info: vec4<f32>, @location(3) colour: vec4<f32>) -> ExO {
    let a = vec2<f32>(f32(vi & 1u) - 0.5, f32(vi >> 1u) - 0.5);
    let width = max(size.x, 0.01);
    let height = max(size.y, 0.01);
    let t = explosion_t(pos_start, size, info);
    let growth = mix(1.0, 3.0, smoothstep(0.0, 0.28, t));
    let w = width * growth;
    let h = height * growth;
    let centre = pos_start.xyz + vec3<f32>(0.0, 0.5 * h, 0.0);
    let wp = centre + u.right.xyz * (a.x * w) + u.up.xyz * (a.y * h);
    var o: ExO;
    o.pos = clip_of(wp);
    o.uv = a + vec2<f32>(0.5);
    o.wp = wp;
    o.depth = dot(wp - u.cam.xyz, cam_forward());
    o.soft = max(0.25 * min(w, h), 1.0);
    o.t = t;
    o.colour = colour.rgb;
    o.intensity = size.z;
    return o;
}
// The sheet's frames from its top-left (images are stored top row first).
fn atlas_uv(local: vec2<f32>, frame: f32) -> vec2<f32> {
    let column = frame - SHEET_COLUMNS * floor(frame / SHEET_COLUMNS);
    let row = floor(frame / SHEET_COLUMNS);
    return vec2<f32>((column + local.x) * CELL.x, SHEET_TOP + row * CELL.y + (1.0 - local.y) * CELL.y);
}
fn explosion_colour(i: ExO) -> vec4<f32> {
    if (i.intensity <= 0.0 || beyond(i.wp)) { discard; }
    let p = clamp(i.t * FRAME_COUNT - 0.5, 0.0, FRAME_COUNT - 1.0);
    let f0 = floor(p);
    let k = p - f0;
    let a = textureSampleLevel(sheet, fxsamp, atlas_uv(i.uv, f0), 0.0);
    let b = textureSampleLevel(sheet, fxsamp, atlas_uv(i.uv, min(f0 + 1.0, FRAME_COUNT - 1.0)), 0.0);
    let sheet_alpha = mix(a.a, b.a, k);
    if (sheet_alpha < 0.02) { discard; }
    let sheet_rgb = mix(a.rgb * a.a, b.rgb * b.a, k) / sheet_alpha;
    let envelope = 1.0 - smoothstep(0.70, 1.0, i.t);
    let flash = exp(-i.t * i.t * 48.0);
    let burst = 1.0 + flash * 2.2;
    let tint = mix(vec3<f32>(1.0), max(i.colour, vec3<f32>(0.001)), 0.35);
    let rgb = sheet_rgb * tint * i.intensity * burst;
    var alpha = sheet_alpha * envelope;
    // Soft edge against the opaque scene.
    let scene = linear_depth(scene_depth_at(i.pos), i.pos.xy / fx.b.zw);
    alpha *= clamp((scene - i.depth) / i.soft, 0.0, 1.0);
    if (alpha < 0.01) { discard; }
    return vec4<f32>(fog_mix(rgb, i.wp), alpha);
}
@fragment fn explosion_fs(i: ExO) -> @location(0) vec4<f32> { return explosion_colour(i); }
@fragment fn explosion_fs_hd(i: ExO) -> @location(0) vec4<f32> {
    let c = explosion_colour(i);
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}

// ---- Heat haze: explosion_haze.vert/frag and heat_haze.vert/frag ----
struct HazeO {
    @builtin(position) pos: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) strength: f32,
    @location(2) seed: f32,
    @location(3) bend: f32,
};
@vertex fn explosion_haze_vs(@builtin(vertex_index) vi: u32, @location(0) pos_start: vec4<f32>, @location(1) size: vec4<f32>,
                             @location(2) info: vec4<f32>, @location(3) colour: vec4<f32>) -> HazeO {
    let a = vec2<f32>(f32(vi & 1u) - 0.5, f32(vi >> 1u) - 0.5);
    var o: HazeO;
    var elapsed = fx.a.x - pos_start.w;
    if (elapsed < 0.0) { elapsed += TIME_WRAP; }
    let s = elapsed / max(size.w, 0.05);
    if (info.w <= 0.5 || info.y > 0.5 || s >= 1.0) {
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        o.at = vec2<f32>(0.0);
        o.strength = 0.0;
        o.seed = 0.0;
        o.bend = 0.0;
        return o;
    }
    let sz = max(max(size.x, size.y) * 1.5, 1.0);
    let centre = pos_start.xyz + vec3<f32>(0.0, 0.5 * size.y + 0.35 * sz * s, 0.0);
    let wp = centre + (u.right.xyz * a.x + u.up.xyz * a.y) * sz;
    let clip = clip_of(wp);
    o.pos = clip;
    o.at = a * 2.0;
    o.strength = smoothstep(0.0, 0.06, s) * pow(1.0 - s, 1.5);
    o.seed = info.x;
    o.bend = 0.04 * clamp(0.5 * fx.a.z * sz / max(clip.w, 1.0), 0.0, 1.0);
    return o;
}
// The frame copy at this pixel moved by `bend` (GL's up is the image's -y).
fn behind(p: vec4<f32>, bend_gl: vec2<f32>) -> vec3<f32> {
    var bend = bend_gl;
    bend.x *= fx.b.w / fx.b.z;
    let uv = p.xy / fx.b.zw;
    return textureSampleLevel(frame_colour, frame_samp, clamp(uv + vec2<f32>(bend.x, -bend.y), vec2<f32>(0.001), vec2<f32>(0.999)), 0.0).rgb;
}
fn explosion_haze(i: HazeO, hd: bool) -> vec4<f32> {
    let r2 = dot(i.at, i.at);
    if (r2 >= 1.0 || i.strength <= 0.0) { discard; }
    let fall = 1.0 - r2;
    let amount = fall * fall * i.strength;
    if (amount < 0.003) { discard; }
    let t = fx.a.x + i.seed * 5.17;
    let p = vec2<f32>(i.at.x * 3.0, i.at.y * 3.0 - t * 2.4);
    let ripple = vec2<f32>(sin(p.y * 3.3 + sin(p.x * 2.3 + t * 1.7)) + 0.5 * sin(p.y * 6.9 - p.x * 3.7 + t * 1.3),
                           0.6 * sin(p.x * 4.1 + p.y * 5.3 - t * 2.9));
    var c = behind(i.pos, ripple * i.bend * amount);
    if (hd) { c = display_to_scene(scene_to_display(c)); }
    return vec4<f32>(c, smoothstep(0.0, 0.15, amount));
}
@fragment fn explosion_haze_fs(i: HazeO) -> @location(0) vec4<f32> { return explosion_haze(i, false); }
@fragment fn explosion_haze_fs_hd(i: HazeO) -> @location(0) vec4<f32> { return explosion_haze(i, true); }

@vertex fn heat_haze_vs(@builtin(vertex_index) vi: u32, @location(0) at: vec4<f32>, @location(1) size: vec2<f32>) -> HazeO {
    let a = vec2<f32>(f32(vi & 1u) - 0.5, f32(vi >> 1u) - 0.5);
    let width = size.x * 0.9;
    let height = size.y * 1.6;
    var right = vec3<f32>(u.right.x, 0.0, u.right.z);
    if (dot(right, right) > 1e-8) { right = normalize(right); } else { right = vec3<f32>(1.0, 0.0, 0.0); }
    let base = at.xyz;
    let wp = base + right * (a.x * width) + vec3<f32>(0.0, (a.y + 0.5) * height, 0.0);
    let clip = clip_of(wp);
    var o: HazeO;
    o.pos = clip;
    o.at = vec2<f32>(a.x * 2.0, a.y + 0.5);
    o.strength = 1.0;
    o.seed = at.w;
    o.bend = 0.045 * clamp(0.5 * fx.a.z * height / max(clip.w, 1.0), 0.0, 1.0);
    return o;
}
fn heat_haze(i: HazeO, hd: bool) -> vec4<f32> {
    let across = 1.0 - i.at.x * i.at.x;
    let amount = across * across * smoothstep(0.0, 0.15, i.at.y) * pow(max(1.0 - i.at.y, 0.0), 1.4);
    if (amount < 0.003) { discard; }
    let t = fx.a.x + i.seed * 7.31;
    let p = vec2<f32>(i.at.x * 2.4, i.at.y * 5.0 - t * 2.6);
    let ripple = vec2<f32>(sin(p.y * 3.3 + sin(p.x * 2.1 + t * 1.9)) + 0.5 * sin(p.y * 7.7 - p.x * 3.1 + t * 1.3),
                           0.45 * sin(p.y * 5.9 + p.x * 4.3 - t * 2.7));
    var c = behind(i.pos, ripple * i.bend * amount);
    if (hd) { c = display_to_scene(scene_to_display(c)); }
    return vec4<f32>(c, smoothstep(0.0, 0.15, amount));
}
@fragment fn heat_haze_fs(i: HazeO) -> @location(0) vec4<f32> { return heat_haze(i, false); }
@fragment fn heat_haze_fs_hd(i: HazeO) -> @location(0) vec4<f32> { return heat_haze(i, true); }

// ---- The haze behind whoever flies (trails.rs) ----
// A ribbon along the way it came, from ahead of its middle to the end of its
// tail. What is drawn at one place along it is what was nearer its middle, so
// that its back half is drawn out over the way; at its rims and its end
// everything is where it was, so there is no seam.
struct TrailO {
    @builtin(position) pos: vec4<f32>,
    // Across, and along (0 its middle, 1 the end; less than 0 ahead).
    @location(0) at: vec2<f32>,
    // To what is drawn here, in parts of the view, times its depth, and that
    // depth: the one through the other goes evenly over the view.
    @location(1) towards: vec3<f32>,
    @location(2) @interpolate(flat) seed: f32,
    @location(3) strength: f32,
    // 1: the patch.
    @location(4) @interpolate(flat) spot: f32,
    @location(5) @interpolate(flat) colour: vec4<f32>,
    // How high the waves are: less the farther away it is.
    @location(6) @interpolate(flat) waves: f32,
};
const TRAIL_PIECES: f32 = 24.0;
fn trail_point(p: ptr<function, array<vec3<f32>, 9>>, x: f32) -> vec3<f32> {
    // Through every point, smoothly.
    let f = clamp(x, 0.0, 1.0) * 6.0;
    let i = min(u32(f), 5u);
    let t = f - f32(i);
    let a = (*p)[i]; let b = (*p)[i + 1u]; let c = (*p)[i + 2u]; let d = (*p)[i + 3u];
    return 0.5 * ((2.0 * b) + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t);
}
// Where what is drawn at `x` is taken from.
fn trail_from(x: f32, face: f32) -> f32 {
    if (x <= face || face >= 0.95) { return x; }
    let a = 0.28;
    let y = (x - face) / (1.0 - face);
    // Softly from none of it to all.
    let pulled = y * (a + (1.0 - a) * y * y);
    return face + (1.0 - face) * mix(y, pulled, smoothstep(0.0, 0.12, y));
}
fn trail_uv(p: vec3<f32>) -> vec2<f32> {
    let c = clip_of(p);
    return vec2<f32>(0.5, -0.5) * c.xy / max(c.w, 1.0) + vec2<f32>(0.5);
}
@vertex fn trail_vs(@builtin(vertex_index) index: u32, @location(0) at: vec4<f32>, @location(1) colour: vec4<f32>,
                    @location(2) how: vec4<f32>, @location(3) p0: vec4<f32>, @location(4) p1: vec4<f32>,
                    @location(5) p2: vec4<f32>, @location(6) p3: vec4<f32>, @location(7) p4: vec4<f32>) -> TrailO {
    // (Between the ribbon and the patch, the last and the first again.)
    let vi = select(select(index, 49u, index == 50u), 52u, index == 51u);
    let size = how.x;
    let first = p0.xyz;
    var p = array<vec3<f32>, 9>(2.0 * at.xyz - first, at.xyz, first, vec3<f32>(p0.w, p1.xy), vec3<f32>(p1.zw, p2.x),
        p2.yzw, p3.xyz, vec3<f32>(p3.w, p4.xy), vec3<f32>(0.0));
    p[8] = 2.0 * p[7] - p[6];
    let to_eye = normalize(u.cam.xyz - at.xyz);
    // The way it goes.
    let away = normalize(at.xyz - p[3]);
    var o: TrailO;
    // How much it is seen from the side.
    let beside = smoothstep(0.3, 0.75, length(cross(away, to_eye)));
    o.waves = clamp(4.5 * size / max(distance(at.xyz, u.cam.xyz), 1.0), 0.0, 1.5);
    let near = smoothstep(0.8, 1.6, distance(at.xyz, u.cam.xyz) / size);
    var to = vec2<f32>(0.0);
    o.seed = at.w;
    o.colour = colour;
    // Where it begins to be drawn out, in its own size from its middle: its
    // face never is. From the side and from behind that is its back; the more
    // its face is seen, or the less it goes the way it looks, the farther out,
    // till nothing of it is touched and only space behind it is.
    let looks = vec3<f32>(p4.z, 0.0, p4.w);
    var face = 0.2;
    if (dot(looks, looks) > 0.5) {
        let flat = vec3<f32>(to_eye.x, 0.0, to_eye.z);
        let seen = dot(looks, flat / max(length(flat), 1e-3));
        face = mix(0.06, 0.55, max(smoothstep(-0.35, 0.4, seen), 1.0 - smoothstep(-0.1, 0.85, dot(looks, away))));
    }
    face = face * size / how.z;
    var wp: vec3<f32>;
    if (vi < 50u) {
        let ahead = 0.5 * size / how.z;
        let y = mix(-ahead, 1.0, f32(vi >> 1u) / TRAIL_PIECES);
        let side = f32(vi & 1u) * 2.0 - 1.0;
        var c = trail_point(&p, y);
        let e = 0.02;
        var way = trail_point(&p, max(y, 0.0) + e) - trail_point(&p, max(y, 0.0) - e * step(e, y));
        if (y < 0.0) { c = at.xyz + (at.xyz - first) / max(distance(at.xyz, first), 1e-3) * (-y * how.z); }
        var across = cross(way, to_eye);
        across = across / max(length(across), 1e-4) * (0.62 * size);
        wp = c + across * side;
        let source = trail_point(&p, trail_from(y, face));
        o.at = vec2<f32>(side, y);
        // (Nothing is taken from beside or behind whoever looks.)
        let deep = min(clip_of(source).w, clip_of(c).w) / size;
        if (y > 0.0) { to = (trail_uv(source) - trail_uv(c)) * smoothstep(0.1, 0.5, deep); }
        o.strength = beside * near * how.y;
        o.spot = 0.0;
    } else {
        let k = vi - 52u;
        let a = vec2<f32>(f32(k & 1u) * 2.0 - 1.0, f32(k >> 1u) * 2.0 - 1.0);
        wp = at.xyz + (u.right.xyz * a.x + u.up.xyz * a.y) * (0.95 * size);
        o.at = a;
        to = trail_uv(at.xyz) - trail_uv(wp);
        // (None of one that comes: its tail is hidden behind it.)
        o.strength = (1.0 - beside) * smoothstep(0.3, 0.8, -dot(away, to_eye)) * near * how.y;
        o.spot = 1.0;
    }
    // In front of its own picture.
    o.pos = clip_of(wp + to_eye * min(0.5 * size, 0.4 * distance(wp, u.cam.xyz)));
    o.towards = vec3<f32>(to * o.pos.w, o.pos.w);
    if (o.strength <= 0.0) { o.pos = vec4<f32>(0.0, 0.0, 2.0, 1.0); }
    return o;
}
fn trail(i: TrailO, hd: bool) -> vec4<f32> {
    let t = fx.a.x + i.seed * 7.31;
    let uv = i.pos.xy / fx.b.zw;
    let to = i.towards.xy / max(i.towards.z, 1e-3);
    var by = vec2<f32>(0.0);
    var glow = 0.0;
    if (i.spot > 0.5) {
        // Going away: drawn out towards whoever looks.
        let r = length(i.at);
        let edge = max(1.0 - r * r, 0.0);
        if (edge <= 0.0) { discard; }
        let turn = atan2(i.at.y, i.at.x);
        let rays = 0.5 + 0.5 * sin(turn * 7.0 + sin(turn * 3.0 + t) * 1.2);
        by = to * (0.36 * smoothstep(0.25, 0.7, r) * edge * edge * (0.9 + 0.2 * rays)) * i.strength;
        glow = edge * edge * smoothstep(0.35, 0.8, r) * (0.6 + 0.4 * rays) * i.strength;
    } else {
        let x = i.at.x;
        let y = i.at.y;
        let rim = pow(max(1.0 - x * x, 0.0), 1.3);
        let behind_it = max(y, 0.0);
        by = to * rim * i.strength;
        let fade = smoothstep(0.12, 0.35, behind_it) * pow(max(1.0 - behind_it, 0.0), 1.2);
        glow = rim * fade * i.strength;
        // Space itself in waves, out behind it.
        let wave = sin(y * 24.0 - t * 11.0 + 2.5 * x * x);
        by += to / max(length(to), 1e-5) * wave * 0.009 * i.waves * fade * rim * i.strength;
        glow = glow * (0.7 + 0.6 * wave);
    }
    var c = textureSampleLevel(frame_colour, frame_samp, clamp(uv + by, vec2<f32>(0.001), vec2<f32>(0.999)), 0.0).rgb;
    if (hd) { c = scene_to_display(c); }
    c = mix(c, i.colour.rgb, clamp(i.colour.a * glow, 0.0, 1.0));
    if (hd) { c = display_to_scene(c); }
    // Only where it bends or colours anything: all are drawn from one copy of
    // the picture, and one that lies over another's must not undo it.
    let bends = smoothstep(0.0, 2.0, length(by * fx.b.zw));
    return vec4<f32>(c, max(bends, smoothstep(0.0, 0.02, i.colour.a * glow)));
}
@fragment fn trail_fs(i: TrailO) -> @location(0) vec4<f32> { return trail(i, false); }
@fragment fn trail_fs_hd(i: TrailO) -> @location(0) vec4<f32> { return trail(i, true); }

// ---- Particles: particle.vert / particle.frag, stateless ----
struct PO {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) glow: vec4<f32>,
    @location(3) shape: vec4<f32>,
    @location(4) wp: vec3<f32>,
    @location(5) depth: f32,
    @location(6) noise: vec2<f32>,
    // It is seen by the lamps' light alone (DUST).
    @location(7) @interpolate(flat) lamps: f32,
};
fn hash_u(v: u32) -> u32 {
    var x = v;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}
fn rand4(seed: u32, index: u32, cycle: u32, salt: u32) -> vec4<f32> {
    let h = hash_u(seed ^ hash_u((index * 0x9E3779B9u) ^ hash_u(cycle * 0x85EBCA6Bu + salt)));
    let a = hash_u(h);
    let b = hash_u(a ^ 0x68E31DA4u);
    let c = hash_u(b ^ 0xB5297A4Du);
    let d = hash_u(c ^ 0x1B56C4E9u);
    return vec4<f32>(f32(a), f32(b), f32(c), f32(d)) * (1.0 / 4294967295.0);
}
fn collapsed() -> PO {
    var o: PO;
    o.pos = vec4<f32>(0.0);
    o.uv = vec2<f32>(0.0);
    o.colour = vec4<f32>(0.0);
    o.glow = vec4<f32>(0.0);
    o.shape = vec4<f32>(0.0);
    o.wp = vec3<f32>(0.0);
    o.depth = 0.0;
    o.noise = vec2<f32>(0.0);
    o.lamps = 0.0;
    return o;
}
@vertex fn particle_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PO {
    let a_pos = vec2<f32>(f32(vi & 1u) - 0.5, f32(vi >> 1u) - 0.5);
    let row = prows[ii / 48u];
    let i = i32(ii % 48u);
    let preset = i32(row.emit.x + 0.5);
    let count = i32(row.emit.y + 0.5);
    if (i >= count || preset <= 0 || preset >= 7) { return collapsed(); }
    let bi = preset * 6;
    let p0 = fx.presets[bi];
    let p1 = fx.presets[bi + 1];
    let p2 = fx.presets[bi + 2];
    let p3 = fx.presets[bi + 3];
    let p4 = fx.presets[bi + 4];
    let p5 = fx.presets[bi + 5];
    let scale = row.emit.z;
    let mode = row.emit.w;
    let life = max(p0.x, 0.05);
    let seed = u32(row.pos_seed.w);
    let index = u32(i);
    var elapsed = fx.a.x - row.extent.z;
    if (elapsed < 0.0) { elapsed += TIME_WRAP; }
    var age: f32;
    var cycle: u32;
    if (mode < 0.5) {
        let phase = rand4(seed, 0xFFFFu, 0u, 7u).x * life;
        let t = elapsed + phase + f32(i) / f32(count) * life;
        let c = floor(t / life);
        age = t - c * life;
        cycle = u32(c);
    } else {
        cycle = 0u;
        age = select(elapsed, life * 0.35, mode > 1.5);
    }
    let r0 = rand4(seed, index, cycle, 0u);
    let r1 = rand4(seed, index, cycle, 1u);
    let r2 = rand4(seed, index, cycle, 2u);
    if (mode > 0.5) { age -= r1.w * life * 0.15; }
    let particle_life = life * (0.7 + 0.3 * r0.w);
    if (age < 0.0 || age > particle_life) { return collapsed(); }
    let a = age / particle_life;
    let w = row.extent.x;
    let h = row.extent.y;
    var offset: vec3<f32>;
    if (p4.x > 0.5) {
        offset = vec3<f32>((r0.x - 0.5) * w, (r0.y - 0.5) * h, (r0.z - 0.5) * min(w * 0.05, 8.0));
    } else {
        let radius = sqrt(r0.x) * 0.5 * w;
        let angle = r0.y * TAU;
        offset = vec3<f32>(cos(angle) * radius, (r0.z - 0.5) * h, sin(angle) * radius);
    }
    if (row.extent.w > 0.0) {
        offset *= vec3<f32>(0.45, 0.15, 0.45);
        offset.y += h * row.extent.w;
    }
    let cos_t = 1.0 - r1.x * (1.0 - cos(p0.z * FPI));
    let sin_t = sqrt(max(0.0, 1.0 - cos_t * cos_t));
    let phi = r1.y * TAU;
    let dir = vec3<f32>(cos(phi) * sin_t, cos_t, sin(phi) * sin_t);
    let speed = p0.y * (0.6 + 0.8 * r1.z) * scale;
    let drag = max(p0.w, 1e-3);
    let decay = exp(-drag * age);
    let gravity = p1.x * scale;
    var pos = row.pos_seed.xyz + offset + dir * speed * (1.0 - decay) / drag + vec3<f32>(0.0, 0.5 * gravity * age * age, 0.0);
    let vel = dir * speed * decay + vec3<f32>(0.0, gravity * age, 0.0);
    let turbulence = p1.y * scale;
    let ph = r2.xyz * TAU;
    pos += turbulence * age * vec3<f32>(sin(age * 1.7 + ph.x), 0.35 * sin(age * 2.3 + ph.y), cos(age * 1.3 + ph.z));
    let grow = 1.0 - (1.0 - a) * (1.0 - a);
    let size = mix(p1.z, p1.w, grow) * (0.7 + 0.6 * r2.w) * scale;
    var alpha = p3.x * smoothstep(0.0, max(p3.y, 1e-3), a) * (1.0 - smoothstep(p3.z, 1.0, a));
    let depth = dot(pos - u.cam.xyz, cam_forward());
    alpha *= smoothstep(4.0, 32.0, depth);
    if (alpha < 0.002 || depth <= 0.0) { return collapsed(); }
    let max_size = 0.35 * 2.0 * depth / max(fx.a.z, 1e-4);
    let rotation = r1.w * TAU + (r2.x - 0.5) * 2.0 * p4.y * age;
    var axis_x = vec2<f32>(cos(rotation), sin(rotation));
    var axis_y = vec2<f32>(-axis_x.y, axis_x.x);
    var size_x = size;
    var size_y = size;
    if (p4.z > 0.0) {
        let v = vec2<f32>(dot(vel, u.right.xyz), dot(vel, u.up.xyz));
        let speed_on_screen = length(v);
        if (speed_on_screen > 1e-3) {
            axis_y = v / speed_on_screen;
            axis_x = vec2<f32>(axis_y.y, -axis_y.x);
            size_y = size + speed_on_screen * p4.z;
        }
    }
    size_x = min(size_x, max_size);
    size_y = min(size_y, max_size);
    let corner = axis_x * a_pos.x * size_x + axis_y * a_pos.y * size_y;
    var o: PO;
    o.pos = clip_of(pos) + vec4<f32>(fx.a.y * corner.x, fx.a.z * corner.y, 0.0, 0.0);
    o.uv = a_pos * 2.0;
    o.colour = vec4<f32>(p2.rgb * row.tint.rgb, p3.w);
    let glow = p5.x * row.tint.w * (1.0 - a) * (1.0 - a) * (1.0 - a);
    o.glow = vec4<f32>(row.light.rgb * glow, p2.w);
    o.shape = vec4<f32>(alpha, p5.y, p4.w, max(min(size_x, size_y) * 0.5, 1.0));
    o.wp = pos;
    o.depth = depth;
    o.noise = r2.yz * 37.0;
    o.lamps = p5.z;
    return o;
}
fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}
fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash12(i), hash12(i + vec2<f32>(1.0, 0.0)), w.x),
               mix(hash12(i + vec2<f32>(0.0, 1.0)), hash12(i + vec2<f32>(1.0, 1.0)), w.x), w.y);
}
// The lamps' light at a mote, in display units: all round it, as it scatters.
fn mote_light(p: vec3<f32>) -> vec3<f32> {
    var light = vec3<f32>(0.0);
    var bits = cell_bits(p);
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var b = bits[word >> 2u][word & 3u];
        while (b != 0u) {
            let k = i32(word * 32u + firstTrailingBit(b));
            b = b & (b - 1u);
            if (lights.l[6 * k + 3].w > 0.0 || (lights.l[6 * k + 2].w < 0.0 && !portal_light(k))) { continue; }
            let to = lights.l[6 * k].xyz - p;
            let att = max(1.0 - length(to) / lights.l[6 * k + 1].w, 0.0);
            light += lights.l[6 * k + 1].rgb * (lights.l[6 * k].w * att * att * spot_lit(k, p));
        }
    }
    return min(light, vec3<f32>(1.5));
}
fn particle_colour(i: PO) -> vec4<f32> {
    let r2 = dot(i.uv, i.uv);
    if (r2 >= 1.0 || beyond(i.wp)) { discard; }
    let hardness = i.shape.y;
    let falloff = pow(1.0 - r2, 1.0 + 2.0 * hardness);
    let q = i.uv * 1.7 + i.noise;
    let n = 0.65 * value_noise(q) + 0.35 * value_noise(q * 2.3 + 11.0);
    let mask = falloff * mix(1.0, clamp(n * 1.6 - 0.15, 0.0, 1.0), i.shape.z);
    var alpha = i.shape.x * mask;
    let scene = linear_depth(scene_depth_at(i.pos), i.pos.xy / fx.b.zw);
    alpha *= clamp((scene - i.depth) / i.shape.w, 0.0, 1.0);
    if (alpha < 0.003) { discard; }
    let light = mix(vec3<f32>(1.0), min(vec3<f32>(0.75) + u.ambient.rgb, vec3<f32>(1.5)), i.colour.a);
    var rgb = i.colour.rgb * light + i.glow.rgb;
    if (i.lamps > 0.0) { rgb = i.colour.rgb * mote_light(i.wp); }
    let opacity = i.glow.a;
    let fog = fog_amount(i.wp);
    rgb = mix(rgb * (1.0 - fog), mix(rgb, u.fog_col.rgb, fog), opacity);
    return vec4<f32>(rgb * alpha, alpha * opacity);
}
@fragment fn particle_fs(i: PO) -> @location(0) vec4<f32> { return particle_colour(i); }
@fragment fn particle_fs_hd(i: PO) -> @location(0) vec4<f32> {
    let c = particle_colour(i);
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}

// ---- Scorch marks: decal.vert / decal.frag, a placed image ----
struct DecO {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i0: vec4<f32>,
    @location(1) @interpolate(flat) i1: vec4<f32>,
    @location(2) @interpolate(flat) i2: vec4<f32>,
    @location(3) @interpolate(flat) i3: vec4<f32>,
    @location(4) @interpolate(flat) params: vec4<f32>,
};
// The unit cube, 36 corners, each face counter-clockwise seen from outside.
fn cube_corner(vi: u32) -> vec3<f32> {
    let face = vi / 6u;
    let k = vi % 6u;
    var st = vec2<f32>(-0.5, -0.5);
    switch (k) {
        case 1u: { st = vec2<f32>(0.5, -0.5); }
        case 2u, 4u: { st = vec2<f32>(0.5, 0.5); }
        case 5u: { st = vec2<f32>(-0.5, 0.5); }
        default: {}
    }
    let axis = face % 3u;
    let sg = select(-1.0, 1.0, face < 3u);
    var n = vec3<f32>(0.0);
    var t1 = vec3<f32>(0.0);
    var t2 = vec3<f32>(0.0);
    if (axis == 0u) { n = vec3<f32>(sg, 0.0, 0.0); t1 = vec3<f32>(0.0, sg, 0.0); t2 = vec3<f32>(0.0, 0.0, 1.0); }
    else if (axis == 1u) { n = vec3<f32>(0.0, sg, 0.0); t1 = vec3<f32>(0.0, 0.0, sg); t2 = vec3<f32>(1.0, 0.0, 0.0); }
    else { n = vec3<f32>(0.0, 0.0, sg); t1 = vec3<f32>(sg, 0.0, 0.0); t2 = vec3<f32>(0.0, 1.0, 0.0); }
    return n * 0.5 + t1 * st.x + t2 * st.y;
}
@vertex fn decal_vs(@builtin(vertex_index) vi: u32,
                    @location(0) m0: vec4<f32>, @location(1) m1: vec4<f32>, @location(2) m2: vec4<f32>, @location(3) m3: vec4<f32>,
                    @location(4) i0: vec4<f32>, @location(5) i1: vec4<f32>, @location(6) i2: vec4<f32>, @location(7) i3: vec4<f32>,
                    @location(8) params: vec4<f32>) -> DecO {
    let model = mat4x4<f32>(m0, m1, m2, m3);
    var o: DecO;
    o.pos = clip_of((model * vec4<f32>(cube_corner(vi), 1.0)).xyz);
    o.i0 = i0;
    o.i1 = i1;
    o.i2 = i2;
    o.i3 = i3;
    o.params = params;
    return o;
}
// Where on its picture (-0.5..0.5) the surface point `local` (in the box,
// facing `normal`) is, and how much of the mark is there; below 0: none.
fn decal_place(i: DecO, local: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let turned = vec3<f32>(dot(vec3<f32>(i.i0.x, i.i1.x, i.i2.x), normal),
                           dot(vec3<f32>(i.i0.y, i.i1.y, i.i2.y), normal),
                           dot(vec3<f32>(i.i0.z, i.i1.z, i.i2.z), normal));
    if (i.params.z > 1.5) {
        // A scorch, as Python projects it.
        let facing = normalize(turned);
        let at = local.xy + facing.xy * local.z;
        if (any(abs(local) > vec3<f32>(0.5)) || facing.z > 0.35) { return vec3<f32>(at, -1.0); }
        return vec3<f32>(at, 1.0 - smoothstep(0.38, 0.5, abs(local.z)));
    }
    // Blood goes round corners at its full size (Rust-only): the picture is
    // laid on the surface it hit and folded where another meets that one, so
    // what does not fit on a wall goes on across the floor.
    let per = vec3<f32>(length(vec3<f32>(i.i0.x, i.i1.x, i.i2.x)),
                        length(vec3<f32>(i.i0.y, i.i1.y, i.i2.y)),
                        length(vec3<f32>(i.i0.z, i.i1.z, i.i2.z)));
    let n = normalize(turned / per);
    let q = local / per;
    // The distance along a surface at any slope, from the fold.
    let at = (q.xy + n.xy * (q.z / max(1.0 - n.z, 0.1))) * per.xy;
    if (n.z > 0.35) { return vec3<f32>(at, -1.0); }
    if (n.z < -0.5) {
        return vec3<f32>(at, 1.0 - smoothstep(0.38, 0.5, abs(local.z)));
    }
    // In front of the surface it hit, one that rises from it on the far side
    // of the mark; behind, one that falls away. Not another room's floor.
    if (abs(q.z) > 0.5 && dot(q.xy, n.xy) * q.z < 0.0) { return vec3<f32>(at, -1.0); }
    return vec3<f32>(at, 1.0);
}
// Blood in the air: a drop is a streak along its way across the view.
struct DropO { @builtin(position) pos: vec4<f32>, @location(0) at: vec2<f32>, @location(1) lit: f32 };
@vertex fn drop_vs(@builtin(vertex_index) vi: u32, @location(0) p: vec4<f32>, @location(1) v: vec4<f32>) -> DropO {
    let at = vec2<f32>(f32(vi & 1u) - 0.5, f32(vi >> 1u) - 0.5);
    let to_eye = normalize(u.cam.xyz - p.xyz);
    let flat = v.xyz - to_eye * dot(v.xyz, to_eye);
    let fast = length(flat);
    let along = select(u.up.xyz, flat / max(fast, 1e-3), fast > 1.0);
    let side = normalize(cross(along, to_eye));
    var o: DropO;
    o.pos = clip_of(p.xyz + side * (at.x * p.w * 0.62 * (0.7 + 0.6 * at.y)) + along * (at.y * (p.w * 0.8 + fast * 0.03)));
    o.at = at * 2.0;
    o.lit = fract(p.w * 7.31);
    return o;
}
fn drop_colour(i: DropO) -> vec4<f32> {
    let r = dot(i.at, i.at);
    if (r > 1.0) { discard; }
    // Dark where one looks through most of it, redder at its thin edge, and
    // as bright as what is behind it; a wet glint on the side of the light.
    let lit = clamp(dot(textureLoad(frame_colour, vec2<i32>(i.pos.xy), 0).rgb, vec3<f32>(0.3, 0.55, 0.15)) * 1.5, 0.05, 1.0);
    let c = mix(vec3<f32>(0.46, 0.035, 0.03), vec3<f32>(0.20, 0.008, 0.01), (1.0 - r) * (0.55 + 0.45 * i.lit));
    let g = i.at - vec2<f32>(-0.3, 0.35);
    let glint = smoothstep(0.10, 0.0, dot(g, g)) * 0.45;
    return vec4<f32>((c + glint * vec3<f32>(1.0, 0.9, 0.86)) * lit, smoothstep(1.0, 0.45, r) * 0.94);
}
@fragment fn drop_fs(i: DropO) -> @location(0) vec4<f32> { return drop_colour(i); }
@fragment fn drop_fs_hd(i: DropO) -> @location(0) vec4<f32> {
    let c = drop_colour(i);
    return vec4<f32>(pow(c.rgb, vec3<f32>(2.2)) * 0.8, c.a);
}
// ---- Blood as a film of liquid. A mark's picture says where it lies and what
// colour it is; how thick it lies there, and what is finer than a picture,
// is made here.
fn blood_hash(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(0.1031, 0.1030));
    q += dot(q, q.yx + 33.33);
    return fract((q.x + q.y) * q.x * 7.13);
}
fn blood_noise(p: vec2<f32>) -> f32 {
    let c = floor(p);
    let f = p - c;
    let w = f * f * (3.0 - 2.0 * f);
    return mix(mix(blood_hash(c), blood_hash(c + vec2<f32>(1.0, 0.0)), w.x),
               mix(blood_hash(c + vec2<f32>(0.0, 1.0)), blood_hash(c + vec2<f32>(1.0, 1.0)), w.x), w.y);
}
// Where to look on the picture for the point `m` (in world units on the
// surface): its outline runs into what is rough there.
fn blood_astray(m: vec2<f32>, seed: f32) -> vec2<f32> {
    let a = vec2<f32>(blood_noise(m * 0.15 + seed), blood_noise(m * 0.15 + seed + 41.7)) - 0.5;
    let b = vec2<f32>(blood_noise(m * 0.55 + seed), blood_noise(m * 0.55 + seed + 23.1)) - 0.5;
    return a * 5.0 + b * 2.0;
}
// How much of the point is covered (x), and how thick it lies there (y,
// about 0.3 to 2).
fn blood_film(st: vec2<f32>, layer: i32, m: vec2<f32>, seed: f32, alpha: f32) -> vec2<f32> {
    // The picture blurred says how far in from the edge this is.
    let r = 0.017;
    let wide = 0.25 * (textureSampleLevel(blood_albedo, fxsamp, st + vec2<f32>(r, r), layer, 3.0).a
                     + textureSampleLevel(blood_albedo, fxsamp, st + vec2<f32>(-r, r), layer, 3.0).a
                     + textureSampleLevel(blood_albedo, fxsamp, st + vec2<f32>(r, -r), layer, 3.0).a
                     + textureSampleLevel(blood_albedo, fxsamp, st + vec2<f32>(-r, -r), layer, 3.0).a);
    let coarse = blood_noise(m * 0.075 + seed * 3.0);
    let fine = blood_noise(m * 0.33 + seed);
    let grain = blood_noise(m * 1.3 + seed);
    let cover = smoothstep(0.30, 0.62, alpha + (grain - 0.5) * 0.22);
    // Thick in the middle, thinner where it ran off, with clots in it.
    var thick = 0.38 + 1.25 * wide * wide * (0.45 + 0.9 * coarse);
    thick += 0.55 * smoothstep(0.62, 0.86, fine) * smoothstep(0.25, 0.7, wide);
    thick *= 0.82 + 0.36 * grain;
    // The rim, where it dries first and gathers.
    let rim = smoothstep(0.35, 0.6, alpha) * (1.0 - smoothstep(0.75, 1.0, alpha));
    return vec2<f32>(cover, thick + 0.5 * rim);
}
// Spit is drawn as blood is, but green, and it eats itself away: what is
// left of it here (x), and the bright edge that eats (y), as `y` of its
// parameters goes from 1 to 0.
fn is_spit(i: DecO) -> bool { return i.params.w > 3.5; }
fn spit_left(m: vec2<f32>, seed: f32, left: f32) -> vec2<f32> {
    if (left >= 1.0) { return vec2<f32>(1.0, 0.0); }
    let k = clamp((0.7 * blood_noise(m * 0.045 + seed) + 0.3 * blood_noise(m * 0.15 + seed * 2.0) - 0.15) / 0.7, 0.0, 1.0);
    let edge = (1.0 - left) * 1.1 - 0.04;
    let off = (k - edge - 0.03) / 0.04;
    return vec2<f32>(smoothstep(edge - 0.03, edge + 0.03, k), exp(-off * off) * min(left * 6.0, 1.0));
}
// Bubbles in spit, one at most in each cell of `size` units: how dark its rim
// is (x), how bright the light in it (y), and which way its skin slopes (zw).
// `px`: how many units a pixel is; what is smaller than that is not drawn.
fn spit_bubbles(m: vec2<f32>, seed: f32, size: f32, px: f32) -> vec4<f32> {
    let there = 1.0 - smoothstep(0.08, 0.25, px / size);
    if (there <= 0.0) { return vec4<f32>(0.0); }
    let p = m / size + seed * 1.7;
    let cell = floor(p);
    let a = blood_hash(cell + 3.1);
    let b = blood_hash(cell + 17.7);
    let c = blood_hash(cell + 41.3);
    if (c > 0.62) { return vec4<f32>(0.0); }
    let r = 0.12 + 0.36 * b * b;
    let d = (fract(p) - (r + (1.0 - 2.0 * r) * vec2<f32>(a, fract(b * 7.7)))) / r;
    let far = length(d);
    if (far >= 1.0) { return vec4<f32>(0.0); }
    let rim = smoothstep(0.35, 0.92, far) * (1.0 - smoothstep(0.94, 1.0, far));
    let light = 1.0 - smoothstep(0.05, 0.5, length(d - vec2<f32>(0.28, 0.3)));
    let dot = 1.0 - smoothstep(0.06, 0.2, length(d + vec2<f32>(0.35, 0.4)));
    return vec4<f32>(rim, 0.55 * light + dot, d * far) * there;
}
// The slime of it: its colour, and which way its bumpy skin slopes. (As
// bright as it is by itself: it glows a little, so it is as green in the dark.)
struct Slime { colour: vec3<f32>, slope: vec2<f32> };
fn spit_slime(m: vec2<f32>, seed: f32, thick: f32, px: f32) -> Slime {
    var s: Slime;
    // Lumps, large and small.
    let w = 1.6;
    let at = m * 0.055 + seed;
    let by = m * 0.17 + seed * 2.0;
    let h = blood_noise(at) * 2.2 + blood_noise(by) * 0.8;
    s.slope = vec2<f32>(blood_noise(at + vec2<f32>(w * 0.055, 0.0)) * 2.2 + blood_noise(by + vec2<f32>(w * 0.17, 0.0)) * 0.8 - h,
                        blood_noise(at + vec2<f32>(0.0, w * 0.055)) * 2.2 + blood_noise(by + vec2<f32>(0.0, w * 0.17)) * 0.8 - h) * 2.2;
    let bubbles = spit_bubbles(m, seed, 26.0, px) + spit_bubbles(m, seed + 5.0, 13.0, px) + spit_bubbles(m, seed + 9.0, 6.0, px);
    s.slope += bubbles.zw * 1.1;
    // Yellow where light comes through it, deep green where it does not.
    let clear = smoothstep(0.35, 0.8, 0.65 * blood_noise(m * 0.028 + seed * 1.3) + 0.35 * blood_noise(m * 0.11 + seed));
    var c = mix(vec3<f32>(0.02, 0.62, 0.02), vec3<f32>(0.46, 1.0, 0.02), clear);
    c = mix(vec3<f32>(0.30, 0.95, 0.05), c, smoothstep(0.35, 0.9, thick));
    c *= clamp(1.0 + dot(s.slope, vec2<f32>(0.45, 0.65)), 0.45, 1.45);
    c *= 1.0 - 0.78 * min(bubbles.x, 1.0);
    s.colour = c + vec3<f32>(0.55, 0.95, 0.15) * min(bubbles.y, 1.2) * 0.7;
    return s;
}
// What the decal multiplies the surface by (`dst * (rgb + 1 - a)`).
fn decal_colour(i: DecO) -> vec4<f32> {
    let to_box = mat4x4<f32>(i.i0, i.i1, i.i2, i.i3);
    let uv = i.pos.xy / fx.b.zw;
    let depth = scene_depth_at(i.pos);
    // The surface's world position: along the pixel's ray, at its depth.
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let d = linear_depth(depth, uv);
    let world = u.cam.xyz + d * (cam_forward() + u.right.xyz * (ndc.x / fx.a.y) + u.up.xyz * (ndc.y / fx.a.z));
    let local = (to_box * vec4<f32>(world, 1.0)).xyz;
    var normal = normalize(cross(dpdx(world), dpdy(world)));
    if (dot(normal, u.cam.xyz - world) < 0.0) { normal = -normal; }
    let place = decal_place(i, local, normal);
    let at = place.xy;
    let mirrored = (i.params.w - 2.0 * floor(i.params.w / 2.0)) > 0.5;
    let across = select(-at.x, at.x, mirrored);
    let st = vec2<f32>(across + 0.5, 0.5 - at.y);
    let is_blood = i.params.z < 1.5;
    let wall = i.params.z < 0.5;
    let variant_count = select(6.0, 8.0, wall);
    let variant = i.params.x - floor(i.params.x / variant_count) * variant_count;
    let layer = i32(variant + select(8.0, 0.0, wall));
    // (The box round a mark is far larger than the mark: most of its pixels
    // end here, before any picture is read.)
    let st_x = dpdx(st);
    let st_y = dpdy(st);
    if (depth >= 0.99999 || place.z < 0.0 || any(abs(at) > vec2<f32>(0.5))) { discard; }
    var texel: vec4<f32>;
    if (is_blood) {
        let per = vec2<f32>(length(vec3<f32>(i.i0.x, i.i1.x, i.i2.x)), length(vec3<f32>(i.i0.y, i.i1.y, i.i2.y)));
        let m = st / per;
        let seed = i.params.x * 1.37;
        let on = st + blood_astray(m, seed) * per;
        texel = textureSampleGrad(blood_albedo, fxsamp, on, layer, st_x, st_y);
        if (texel.a <= 0.1) { discard; }
        let film = blood_film(on, layer, m, seed, texel.a);
        if (is_spit(i)) {
            let whole = film.x * place.z;
            let here = whole * spit_left(m, seed, i.params.y).x;
            let green = min(spit_slime(m, seed, film.y, length(st_x / per)).colour, vec3<f32>(1.0));
            // Where it was the surface stays dark, and that goes last.
            let stain = (whole - here) * 0.2 * smoothstep(0.0, 0.3, i.params.y);
            return vec4<f32>(green * here, here + stain);
        }
        let amount = film.x * i.params.y * place.z;
        // What light is left after a way through so much of it: a thin film
        // is a clear red, where it is deep next to nothing comes back, and
        // that is brown rather than red.
        let one = max(texel.rgb * vec3<f32>(0.86, 0.80, 0.72), vec3<f32>(0.010));
        let deep = smoothstep(0.7, 1.7, film.y);
        let through = pow(one, vec3<f32>(film.y * 1.45)) + vec3<f32>(0.016, 0.006, 0.004) * deep;
        return vec4<f32>(through * amount, amount);
    } else {
        texel = textureSampleGrad(scorch, fxsamp, st, st_x, st_y);
    }
    let ends = place.z;
    let amount = texel.a * i.params.y * ends;
    if (amount <= 0.004) { discard; }
    return vec4<f32>(texel.rgb * (amount * 2.0), amount);
}
fn decal_under(p: vec4<f32>) -> vec3<f32> { return textureLoad(frame_colour, vec2<i32>(p.xy), 0).rgb; }
// Spit hides what it lies on: only how light it is about there comes
// through (`own`: how light the slime is by itself, so that it glows).
fn decal_beneath(i: DecO, own: f32) -> vec3<f32> {
    let c = decal_under(i.pos);
    if (!is_spit(i)) { return c; }
    let most = vec2<f32>(fx.b.zw) - vec2<f32>(1.0);
    var about = c;
    for (var k = 0; k < 4; k++) {
        let to = vec2<f32>(f32(k & 1) - 0.5, f32(k >> 1) - 0.5) * 42.0 + vec2<f32>(f32(k) * 5.0 - 7.0, 0.0);
        about += decal_under(vec4<f32>(clamp(i.pos.xy + to, vec2<f32>(0.0), most), 0.0, 1.0));
    }
    return vec3<f32>(own + dot(about, vec3<f32>(0.3, 0.55, 0.15)) * 0.2);
}
// Thick blood is red by itself, on black brick too: what of the light that
// falls on it (no lamp's shadow asked for) it gives back.
fn blood_body(i: DecO, amount: f32, under: vec3<f32>) -> vec3<f32> {
    if (i.params.z > 1.5 || is_spit(i) || amount < 0.05) { return vec3<f32>(0.0); }
    let uv = i.pos.xy / fx.b.zw;
    let d = linear_depth(scene_depth_at(i.pos), uv);
    let p = u.cam.xyz + d * (cam_forward() + u.right.xyz * ((uv.x * 2.0 - 1.0) / fx.a.y) + u.up.xyz * ((1.0 - uv.y * 2.0) / fx.a.z));
    var light = 0.1 + u.ambient.g;
    var cell = cell_bits(p);
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            if (lights.l[6 * k + 3].w > 0.0 || lights.l[6 * k + 2].w < 0.0) { continue; }
            let to = light_from(k, p);
            let near = max(1.0 - length(to) / lights.l[6 * k + 1].w, 0.0);
            light += dot(lights.l[6 * k + 1].rgb, vec3<f32>(0.3, 0.55, 0.15)) * lights.l[6 * k].w * near * near * source_fade(k, to) * 0.6;
        }
    }
    // (No brighter than what is about it says: this asks no shadow.)
    light = min(light, dot(under, vec3<f32>(0.3, 0.55, 0.15)) * 7.0 + 0.004);
    return vec3<f32>(0.30, 0.022, 0.018) * min(light, 1.2) * amount;
}
@fragment fn decal_fs(i: DecO) -> @location(0) vec4<f32> {
    let c = decal_colour(i);
    let under = decal_beneath(i, 0.68);
    return vec4<f32>(c.rgb * under + blood_body(i, c.a, under), c.a);
}
fn blood_body_hd(i: DecO, amount: f32, under: vec3<f32>) -> vec3<f32> {
    if (i.params.z > 1.5 || is_spit(i) || amount < 0.05) { return vec3<f32>(0.0); }
    let uv = i.pos.xy / fx.b.zw;
    let d = linear_depth(scene_depth_at(i.pos), uv);
    let p = u.cam.xyz + d * (cam_forward() + u.right.xyz * ((uv.x * 2.0 - 1.0) / fx.a.y) + u.up.xyz * ((1.0 - uv.y * 2.0) / fx.a.z));
    var light = to_lin(vec3<f32>(0.1) + u.ambient.xyz).g;
    var cell = cell_bits(p);
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            if (lights.l[6 * k + 3].w > 0.0 || lights.l[6 * k + 2].w < 0.0) { continue; }
            let to = light_from(k, p);
            let near = max(1.0 - length(to) / lights.l[6 * k + 1].w, 0.0);
            light += dot(lights.l[6 * k + 5].rgb, vec3<f32>(0.3, 0.55, 0.15)) * pow(max(lights.l[6 * k].w * near * near * source_fade(k, to), 0.0), 2.2) * 0.6;
        }
    }
    // (No brighter than what is about it says: this asks no shadow.)
    light = min(light, dot(under, vec3<f32>(0.3, 0.55, 0.15)) * 7.0 + 0.004);
    return vec3<f32>(0.115, 0.004, 0.003) * min(light, 1.2) * amount;
}
// Advanced: Python converts the output to a gamma-encoded scene value and
// multiplies its gamma-encoded frame; the HDR target here is linear, so
// the factor is raised to 2.2 (the same picture).
@fragment fn decal_fs_hd(i: DecO) -> @location(0) vec4<f32> {
    let c = decal_colour(i);
    if (is_spit(i)) { return vec4<f32>(display_to_scene(c.rgb) * decal_beneath(i, 0.40), c.a); }
    let g = pow(display_to_scene(c.rgb), vec3<f32>(1.0 / 2.2));
    let m = pow(max(g + vec3<f32>(1.0 - c.a), vec3<f32>(0.0)), vec3<f32>(2.2));
    return vec4<f32>((m - vec3<f32>(1.0 - c.a)) * decal_under(i.pos) + blood_body_hd(i, c.a, decal_under(i.pos)), c.a);
}

// How far the point `p` is behind what the frame shows there (y), and
// whether it is on screen (x: 1, else -1). The sky is behind everything.
fn blood_gap(p: vec3<f32>) -> vec2<f32> {
    let clip = clip_of(p);
    if (clip.w <= 0.001) { return vec2<f32>(-1.0, 0.0); }
    let uv = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    if (any(uv < vec2<f32>(0.002)) || any(uv > vec2<f32>(0.998))) { return vec2<f32>(-1.0, 0.0); }
    let dims = vec2<i32>(textureDimensions(frame_depth));
    let pixel = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    let depth = textureLoad(frame_depth, pixel, 0);
    if (depth >= 0.99999) { return vec2<f32>(1.0, -1.0); }
    return vec2<f32>(1.0, dot(p - u.cam.xyz, cam_forward()) - linear_depth(depth, uv));
}
// Wet blood response: normal-map perturbation, roughness-controlled
// highlights, and a short screen-space reflection march. The first decal
// pass supplies colour/coverage; this pass only adds reflected light.
fn blood_specular(i: DecO) -> vec3<f32> {
    if (i.params.z >= 1.5) { return vec3<f32>(0.0); }
    let to_box = mat4x4<f32>(i.i0, i.i1, i.i2, i.i3);
    let uv = i.pos.xy / fx.b.zw;
    let depth = scene_depth_at(i.pos);
    if (depth >= 0.99999) { return vec3<f32>(0.0); }
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let d = linear_depth(depth, uv);
    let world = u.cam.xyz + d * (cam_forward() + u.right.xyz * (ndc.x / fx.a.y) + u.up.xyz * (ndc.y / fx.a.z));
    let local = (to_box * vec4<f32>(world, 1.0)).xyz;
    var normal = normalize(cross(dpdx(world), dpdy(world)));
    if (dot(normal, u.cam.xyz - world) < 0.0) { normal = -normal; }
    let place = decal_place(i, local, normal);
    let at = place.xy;
    let mirrored = (i.params.w - 2.0 * floor(i.params.w / 2.0)) > 0.5;
    let across = select(-at.x, at.x, mirrored);
    let st = vec2<f32>(across + 0.5, 0.5 - at.y);
    // (Before anything ends here for some pixels only.)
    let dx_uv = dpdx(st);
    let dy_uv = dpdy(st);
    if (place.z < 0.0 || any(abs(at) > vec2<f32>(0.5))) {
        return vec3<f32>(0.0);
    }
    let ends = place.z;
    let wall = i.params.z < 0.5;
    let variant_count = select(6.0, 8.0, wall);
    let variant = i.params.x - floor(i.params.x / variant_count) * variant_count;
    let layer = i32(variant + select(8.0, 0.0, wall));
    let per = vec2<f32>(length(vec3<f32>(i.i0.x, i.i1.x, i.i2.x)), length(vec3<f32>(i.i0.y, i.i1.y, i.i2.y)));
    let m = st / per;
    let seed = i.params.x * 1.37;
    let on = st + blood_astray(m, seed) * per;
    let albedo = textureSampleGrad(blood_albedo, fxsamp, on, layer, dx_uv, dy_uv);
    if (albedo.a <= 0.1) { return vec3<f32>(0.0); }
    let film = blood_film(on, layer, m, seed, albedo.a);
    let normal_tex = textureSampleGrad(blood_normal, fxsamp, st, layer, dx_uv, dy_uv);
    let material = textureSampleGrad(blood_material, fxsamp, st, layer, dx_uv, dy_uv);
    var coverage = film.x * i.params.y * ends;
    var fizz = vec3<f32>(0.0);
    var skin = vec2<f32>(0.0);
    if (is_spit(i)) {
        let spit = spit_left(m, seed, i.params.y);
        coverage = film.x * ends * spit.x;
        fizz = vec3<f32>(0.45, 0.80, 0.10) * (film.x * ends * spit.y);
        let slime = spit_slime(m, seed, film.y, length(dx_uv / per));
        skin = slime.slope;
    }
    if (coverage <= 0.008) { return fizz; }

    // Screen-space derivatives provide a tangent frame for the decal normal.
    let dx_world = dpdx(world);
    let dy_world = dpdy(world);
    let det = dx_uv.x * dy_uv.y - dy_uv.x * dx_uv.y;
    let inv_det = select(-1.0, 1.0, det >= 0.0) / max(abs(det), 1e-6);
    let tangent = normalize((dx_world * dy_uv.y - dy_world * dx_uv.y) * inv_det + normal * 1e-6);
    var bitangent = normalize((dy_world * dx_uv.x - dx_world * dy_uv.x) * inv_det + normal * 1e-6);
    if (dot(cross(tangent, bitangent), normal) < 0.0) { bitangent = -bitangent; }
    // It bulges at its edge, and its skin is not even: what is thin follows
    // the roughness under it, what is thick lies smooth with slow waves.
    let e = 1.0 / 128.0;
    let bulge = vec2<f32>(
        textureSampleLevel(blood_albedo, fxsamp, on + vec2<f32>(e, 0.0), layer, 1.5).a
            - textureSampleLevel(blood_albedo, fxsamp, on - vec2<f32>(e, 0.0), layer, 1.5).a,
        textureSampleLevel(blood_albedo, fxsamp, on + vec2<f32>(0.0, e), layer, 1.5).a
            - textureSampleLevel(blood_albedo, fxsamp, on - vec2<f32>(0.0, e), layer, 1.5).a);
    let far_off = length(u.cam.xyz - world);
    let near = 1.0 - smoothstep(250.0, 900.0, far_off);
    let w = 0.35;
    let n0 = blood_noise(m * 0.9 + seed);
    let grainy = vec2<f32>(blood_noise(m * 0.9 + seed + vec2<f32>(w, 0.0)) - n0,
                           blood_noise(m * 0.9 + seed + vec2<f32>(0.0, w)) - n0);
    let s0 = blood_noise(m * 0.16 + seed);
    let slow = vec2<f32>(blood_noise(m * 0.16 + seed + vec2<f32>(w, 0.0)) - s0,
                         blood_noise(m * 0.16 + seed + vec2<f32>(0.0, w)) - s0);
    let thin = 1.0 - smoothstep(0.5, 1.2, film.y);
    let slope = -bulge * 0.9 - grainy * (0.35 + 0.9 * thin) * near - slow * 0.45 + skin;
    let mapped = normalize(
        tangent * ((normal_tex.r * 2.0 - 1.0) * 0.52 + slope.x) +
        bitangent * ((normal_tex.g * 2.0 - 1.0) * 0.52 + slope.y) +
        normal * max(normal_tex.b, 0.35)
    );
    let view_dir = normalize(u.cam.xyz - world);
    let reflected = reflect(-view_dir, mapped);
    let roughness = clamp(material.g + 0.45 * thin, 0.075, 0.78);
    let ndv = max(dot(mapped, view_dir), 0.0);
    let fresnel = 0.10 + 0.90 * pow(1.0 - ndv, 5.0);

    // Trace increasing steps against opaque scene depth until the ray is
    // behind it, then halve the last step, so that what is mirrored follows
    // on without bands. Four taps introduce a roughness-scaled reflection
    // blur without requiring another target.
    var reflected_colour = vec3<f32>(0.0);
    var found = false;
    var before = 0.25;
    for (var step = 0u; step < 8u; step += 1u) {
        var travel = 9.0 * pow(1.62, f32(step));
        let gap = blood_gap(world + reflected * travel);
        if (gap.x < 0.0) { break; }
        if (gap.y <= 0.0) { before = travel; continue; }
        let far = travel;
        for (var k = 0; k < 6; k++) {
            let mid = (before + travel) * 0.5;
            if (blood_gap(world + reflected * mid).y > 0.0) { travel = mid; } else { before = mid; }
        }
        let hit = world + reflected * travel;
        let clip = clip_of(hit);
        let sample_uv = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
        let end = blood_gap(hit);
        // Gone behind something nearer, not into it.
        if (end.x < 0.0 || abs(end.y) > max(2.0, travel * 0.05)) { before = far; continue; }
        let blur = roughness * 0.010;
        reflected_colour = (
            textureSampleLevel(frame_colour, frame_samp, sample_uv + vec2<f32>(blur, 0.0), 0.0).rgb +
            textureSampleLevel(frame_colour, frame_samp, sample_uv - vec2<f32>(blur, 0.0), 0.0).rgb +
            textureSampleLevel(frame_colour, frame_samp, sample_uv + vec2<f32>(0.0, blur), 0.0).rgb +
            textureSampleLevel(frame_colour, frame_samp, sample_uv - vec2<f32>(0.0, blur), 0.0).rgb
        ) * 0.25;
        // The frame is as it was before the blood: a mark that mirrors the
        // surface it runs down mirrors its own blood there.
        let own = (to_box * vec4<f32>(hit, 1.0)).xyz;
        if (all(abs(own) < vec3<f32>(0.5))) {
            let own_st = vec2<f32>(select(-own.x, own.x, mirrored) + 0.5, 0.5 - own.y);
            let mark = textureSampleLevel(blood_albedo, fxsamp, own_st, layer, 0.0);
            let there = mark.a * i.params.y;
            reflected_colour *= mark.rgb * (there * 0.95) + vec3<f32>(1.0 - there);
        }
        // Fading toward the view's edges, past which there is nothing to
        // mirror, and with the way there.
        let rim = smoothstep(vec2<f32>(0.0), vec2<f32>(0.25), sample_uv)
                * smoothstep(vec2<f32>(0.0), vec2<f32>(0.25), vec2<f32>(1.0) - sample_uv);
        reflected_colour *= rim.x * rim.y * (1.0 - smoothstep(40.0, 200.0, travel));
        found = true;
        break;
    }

    // What is off the screen it mirrors too: a room or a sky, brighter above
    // and in patches, as windows and lamps are. Smooth blood shows them
    // sharp, and rough blood only that it is brighter there.
    let way = reflected.xz / (0.45 + abs(reflected.y)) * 1.7;
    let soft = mix(0.05, 0.40, roughness);
    let patches = smoothstep(0.66 - soft, 0.66 + soft, blood_noise(way + 7.3) * 0.75 + blood_noise(way * 2.6) * 0.25);
    let above = smoothstep(-0.15, 0.7, reflected.y);
    let room = (0.015 + 0.05 * above + 1.7 * above * patches * patches * (1.0 - roughness)) * (0.35 + 0.65 * fresnel);
    let key = room * select(0.34, 0.12, found);
    let reflection_term = select(vec3<f32>(0.0), reflected_colour * fresnel * 0.7, found);
    // Only as bright as the light that falls here: no shine in the dark.
    let lit = clamp(dot(decal_under(i.pos), vec3<f32>(0.3, 0.55, 0.15)) * 1.7, 0.0, 1.0);
    return fizz + (reflection_term + vec3<f32>(1.0, 0.93, 0.88) * (key * lit)) * coverage * 0.85;
}
@fragment fn blood_spec_fs(i: DecO) -> @location(0) vec4<f32> {
    return vec4<f32>(blood_specular(i), 0.0);
}
@fragment fn blood_spec_fs_hd(i: DecO) -> @location(0) vec4<f32> {
    return vec4<f32>(blood_specular(i), 0.0);
}
"#;

const FIRE_SHADER: &str = r#"
// ---- FIRE / ORB / CUSTOM: sprite.vert / sprite.frag, facing the camera ----
struct FireO {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) frame: u32,
    @location(2) wp: vec3<f32>,
};
@group(3) @binding(0) var frames: texture_2d_array<f32>;
@group(3) @binding(1) var anim_samp: sampler;
@vertex fn fire_vs(@builtin(vertex_index) vi: u32, @location(0) c: vec3<f32>, @location(1) size: vec2<f32>,
                   @location(2) frame: u32) -> FireO {
    let a = vec2<f32>(f32(vi & 1u) - 0.5, f32(vi >> 1u) - 0.5);
    // (A height below 0: it lies flat, as a circle on the floor does.)
    let lies = size.y < 0.0;
    let right = select(u.right.xyz, vec3<f32>(1.0, 0.0, 0.0), lies);
    let up = select(u.up.xyz, vec3<f32>(0.0, 0.0, 1.0), lies);
    let wp = c + right * a.x * size.x + up * a.y * abs(size.y);
    var o: FireO;
    o.pos = clip_of(wp);
    o.uv = vec2<f32>(a.x + 0.5, 0.5 - a.y);
    o.frame = frame;
    o.wp = wp;
    return o;
}
fn fire_texel(i: FireO) -> vec4<f32> {
    let t = textureSample(frames, anim_samp, i.uv, i.frame);
    if (t.a < 0.1 || beyond(i.wp)) { discard; }
    return t;
}
@fragment fn fire_fs(i: FireO) -> @location(0) vec4<f32> {
    let t = fire_texel(i);
    return vec4<f32>(mix(t.rgb, u.fog_col.rgb, fog_amount(i.wp)), t.a);
}
@fragment fn fire_fs_hd(i: FireO) -> @location(0) vec4<f32> {
    let t = fire_texel(i);
    return vec4<f32>(mix(display_to_scene(t.rgb), u.hd_fog.rgb, fog_amount(i.wp)), t.a);
}

"#;
