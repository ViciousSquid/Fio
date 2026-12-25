//! The opaque world at 2, 4 or 8 samples a pixel (the console's
//! `antialiasing`): the targets it is drawn into, and how they become the one
//! sample a pixel that everything after the sky reads and draws on.
//!
//! What is drawn multisampled is what writes the depth, and the sky behind
//! it (`Stage::Opaque`, `Stage::Sky`). Before the decals it is resolved once:
//!
//! * the depth to the pixel's farthest sample. What lies on a surface (a
//!   decal, a portal's shimmer) is tested at the pixel's middle, which is
//!   never behind the farthest; and what is blended before the background of
//!   an edge (water, fog) covers the edge's pixels too, which would else be
//!   left clear of it: a halo;
//! * Classic's colour, display values, by the hardware as its pass ends, the
//!   samples never stored;
//! * Advanced's light weighted by how it will be shown (`1 / (1 + light)`):
//!   a plain mean of a lamp and a dark wall is a lamp still, and the edge as
//!   jagged as before. Its mark for the reflections and the surface's data
//!   are the farthest sample's: a mean of two normals is neither's.
//!
//! Nothing here exists until a count is asked for ([`Sampled`], [`Resolver`]).

use std::sync::OnceLock;

use crate::later;
use fio_app::drawn::{Begin as _, Draw as _};

/// A pipeline of the opaque stages: at one sample a pixel as any other's
/// (later.rs), at more when first drawn so, and never before.
pub struct Sampled {
    one: later::RenderPipeline,
    kept: later::Kept,
    /// Its shader written again, for so many samples a pixel.
    shader: Box<dyn Fn(u32) -> later::ShaderModule + Send + Sync>,
    many: OnceLock<later::RenderPipeline>,
}

impl Sampled {
    pub fn new(
        device: &later::Device,
        shader: impl Fn(u32) -> later::ShaderModule + Send + Sync + 'static,
        d: &later::RenderPipelineDescriptor<'_>,
    ) -> Sampled {
        Sampled {
            one: device.create_render_pipeline(d),
            kept: later::Kept::new(device, d),
            shader: Box::new(shader),
            many: OnceLock::new(),
        }
    }

    /// For `samples` a pixel: 1, or the count in use since [`Sampled::free`].
    pub fn at(&self, samples: u32) -> &later::RenderPipeline {
        if samples == 1 {
            return &self.one;
        }
        self.many
            .get_or_init(|| self.kept.at(samples, &(self.shader)(samples)))
    }

    pub fn free(&mut self) {
        self.many = OnceLock::new();
    }
}

/// A pipeline's multisampling.
pub fn state(samples: u32) -> wgpu::MultisampleState {
    wgpu::MultisampleState {
        count: samples,
        ..Default::default()
    }
}

/// The world's surfaces' shader (`gfx::shader_3d`'s own part) for `samples` a
/// pixel: a cut-out texture's edge covers as many of them as its alpha says,
/// one shading a pixel as ever. The colour's alpha is taken (a reflectance),
/// so the shader gives the samples itself.
pub fn cut_out_shader(shader: &str, samples: u32) -> String {
    shader
        .replace(BEYOND, &format!("let edge = fwidth(t.a);\n    {BEYOND}"))
        .replace(
            CUT,
            "cover = clamp((t.a - 0.1) / max(edge, 1e-4) + 0.5, 0.0, 1.0);\n    if (sample_mask() == 0u) { discard; return vec4<f32>(0.0); }",
        )
        // The same entry points, giving the samples.
        .replace("fn fs(", "fn fs_one(")
        .replace("fn fs_hd(", "fn fs_hd_one(")
        + &CUT_OUT_WGSL.replace("SAMPLES", &format!("{samples}.0"))
}

/// Where the surfaces' shader leaves out a fragment.
const BEYOND: &str = "if (beyond(i.wp)) { discard; return vec4<f32>(0.0); }";
const CUT: &str = "if (t.a < 0.1) { discard; return vec4<f32>(0.0); }";

const CUT_OUT_WGSL: &str = r#"
//#both
var<private> cover: f32 = 1.0;
fn sample_mask() -> u32 { return (1u << u32(cover * SAMPLES + 0.5)) - 1u; }
struct ManyOut { @location(0) colour: vec4<f32>, @builtin(sample_mask) mask: u32 };
struct ManyHdOut { @location(0) colour: vec4<f32>, @location(1) data: vec4<f32>, @builtin(sample_mask) mask: u32 };
@fragment fn fs(i: VO) -> ManyOut {
    let c = shade_classic(i);
    return ManyOut(c, sample_mask());
}
@fragment fn fs_hd(i: VO) -> ManyHdOut {
    let c = shade_hd(i);
    return ManyHdOut(c, hd_data, sample_mask());
}
"#;

const RESOLVE_WGSL: &str = r#"
const SAMPLES: i32 = COUNT;
@group(0) @binding(0) var depths: texture_depth_multisampled_2d;
@group(0) @binding(1) var colours: texture_multisampled_2d<f32>;
@group(0) @binding(2) var datas: texture_multisampled_2d<f32>;
@group(0) @binding(3) var<uniform> exposure: vec4<f32>;
@vertex fn resolve_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((vi << 1u) & 2u) * 2.0 - 1.0, f32(vi & 2u) * 2.0 - 1.0, 0.0, 1.0);
}
// The farthest sample, and how far.
struct Far { at: i32, depth: f32 };
fn farthest(p: vec2<i32>) -> Far {
    var far = Far(0, textureLoad(depths, p, 0));
    for (var k = 1; k < SAMPLES; k++) {
        let d = textureLoad(depths, p, k);
        if (d > far.depth) { far = Far(k, d); }
    }
    return far;
}
@fragment fn depth_fs(@builtin(position) pos: vec4<f32>) -> @builtin(frag_depth) f32 {
    return farthest(vec2<i32>(pos.xy)).depth;
}
struct HdOut { @location(0) colour: vec4<f32>, @location(1) data: vec4<f32>, @builtin(frag_depth) depth: f32 };
@fragment fn hd_fs(@builtin(position) pos: vec4<f32>) -> HdOut {
    let p = vec2<i32>(pos.xy);
    let far = farthest(p);
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < SAMPLES; k++) {
        let c = textureLoad(colours, p, k).rgb;
        let w = 1.0 / (1.0 + max(c.r, max(c.g, c.b)) * exposure.x);
        sum += vec4<f32>(c, 1.0) * w;
    }
    return HdOut(vec4<f32>(sum.rgb / sum.w, textureLoad(colours, p, far.at).a), textureLoad(datas, p, far.at), far.depth);
}
"#;

/// The counts `adapter` draws all of `formats` at.
pub fn can_draw(
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    formats: &[wgpu::TextureFormat],
    samples: u32,
) -> bool {
    // Without the feature the device allows no more than WebGPU promises.
    let own = wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
    (samples == 4 || device.features().contains(own))
        && formats.iter().all(|f| {
            let can = adapter.get_texture_format_features(*f).flags;
            can.sample_count_supported(samples)
        })
}

/// How one renderer's samples become one a pixel (`hd`: Advanced's).
pub struct Resolver {
    samples: u32,
    hd: bool,
    formats: [wgpu::TextureFormat; 2],
    layout: wgpu::BindGroupLayout,
    pipe: later::RenderPipeline,
}

/// One view's multisampled targets.
pub struct Multi {
    size: [u32; 2],
    hd: bool,
    pub colour: wgpu::TextureView,
    /// Advanced's surfaces' data.
    pub data: Option<wgpu::TextureView>,
    pub depth: wgpu::TextureView,
    exposure: Option<wgpu::Buffer>,
    bind: wgpu::BindGroup,
}

impl Resolver {
    /// `formats`: the colour's and the depth's; Advanced's data has its own.
    pub fn new(
        device: &wgpu::Device,
        samples: u32,
        formats: [wgpu::TextureFormat; 2],
        hd: bool,
    ) -> Resolver {
        let picture = |sample_type| wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: true,
        };
        let plain = wgpu::TextureSampleType::Float { filterable: false };
        let block = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let types = [
            picture(wgpu::TextureSampleType::Depth),
            picture(plain),
            picture(plain),
            block,
        ];
        let entries: Vec<_> = (0..)
            .zip(types)
            .take(if hd { 4 } else { 1 })
            .map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty,
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("resolve"),
            entries: &entries,
        });
        let device = later::Device::new(device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("resolve"),
            source: wgpu::ShaderSource::Wgsl(
                RESOLVE_WGSL.replace("COUNT", &samples.to_string()).into(),
            ),
        });
        let targets = [
            Some(formats[0].into()),
            Some(crate::hd_post::DATA_FORMAT.into()),
        ];
        let pipe = device.create_render_pipeline(&later::RenderPipelineDescriptor {
            label: Some("resolve"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("resolve"),
                    bind_group_layouts: &[Some(&layout)],
                    immediate_size: 0,
                }),
            ),
            vertex: later::VertexState {
                module: &module,
                entry_point: Some("resolve_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(later::FragmentState {
                module: &module,
                entry_point: Some(if hd { "hd_fs" } else { "depth_fs" }),
                compilation_options: Default::default(),
                targets: if hd { &targets } else { &[] },
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: formats[1],
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Resolver {
            samples,
            hd,
            formats,
            layout,
            pipe,
        }
    }

    /// The targets of a view of `size`.
    pub fn targets(&self, device: &wgpu::Device, size: [u32; 2]) -> Multi {
        let &Resolver { samples, hd, .. } = self;
        let [colour_format, depth_format] = self.formats;
        let texture = |format, usage| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("multisampled"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            });
            t.create_view(&Default::default())
        };
        let read = wgpu::TextureUsages::TEXTURE_BINDING;
        // Classic's colour is resolved as its only pass ends: a tile-based
        // chip need not keep memory for it at all.
        let colour = texture(
            colour_format,
            if hd {
                read
            } else {
                wgpu::TextureUsages::TRANSIENT_ATTACHMENT
            },
        );
        let data = hd.then(|| texture(crate::hd_post::DATA_FORMAT, read));
        let depth = texture(depth_format, read);
        let exposure = hd.then(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("resolve"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let mut parts = vec![wgpu::BindingResource::TextureView(&depth)];
        if let (Some(data), Some(exposure)) = (&data, &exposure) {
            parts.extend([
                wgpu::BindingResource::TextureView(&colour),
                wgpu::BindingResource::TextureView(data),
                exposure.as_entire_binding(),
            ]);
        }
        let entries: Vec<_> = (0..)
            .zip(parts)
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("resolve"),
            layout: &self.layout,
            entries: &entries,
        });
        Multi {
            size,
            hd,
            colour,
            data,
            depth,
            exposure,
            bind,
        }
    }

    /// `from`'s samples into one a pixel: the depth into `depth`; Advanced's
    /// colour and data into `hd` (Classic's colour was resolved as its pass
    /// ended).
    pub fn resolve(
        &self,
        enc: &mut wgpu::CommandEncoder,
        from: &Multi,
        hd: Option<[&wgpu::TextureView; 2]>,
        depth: &wgpu::TextureView,
    ) {
        // (Every pixel is written: nothing to load.)
        let attach = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let colours = hd.map(|views| views.map(attach));
        let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
            label: Some("resolve"),
            color_attachments: colours.as_ref().map_or(&[], |c| &c[..]),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, &from.bind, &[]);
        pass.draw_list(0..3, 0..1);
    }
}

impl Multi {
    /// The pass of the opaque stages and the sky: Classic's (`clear`) the
    /// only one, resolved into `colour` as it ends; Advanced's goes on with
    /// its surfaces, which [`Resolver::resolve`] reads.
    pub fn begin_view<'e>(
        &self,
        enc: &'e mut wgpu::CommandEncoder,
        colour: &wgpu::TextureView,
        clear: Option<wgpu::Color>,
    ) -> wgpu::RenderPass<'e> {
        enc.begin_counted(&wgpu::RenderPassDescriptor {
            label: Some("view, multisampled"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.colour,
                depth_slice: None,
                resolve_target: (!self.hd).then_some(colour),
                ops: wgpu::Operations {
                    load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                    store: if self.hd {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: if clear.is_some() {
                        wgpu::LoadOp::Clear(1.0)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        })
    }

    pub fn fits(&self, size: [u32; 2], hd: bool) -> bool {
        self.size == size && self.hd == hd
    }

    /// The exposure Advanced's frame will be shown with.
    pub fn begin(&self, queue: &crate::uploads::Queue, exposure: f64) {
        if let Some(b) = &self.exposure {
            queue.write_buffer(b, 0, bytemuck::bytes_of(&[exposure as f32, 0.0, 0.0, 0.0]));
        }
    }
}
