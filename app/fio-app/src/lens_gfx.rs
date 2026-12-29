//! The lens's water drawn (`core/lens_water_gl.py`; the drops are
//! `fio_app::lens_water`): the finished 3D view is copied and drawn back
//! through the drops, each a little lens that shows the view turned over,
//! small and out of focus. Under the HUD. Nothing is made or drawn while
//! the glass is dry.

use fio_app::drawn::{Begin as _, Draw as _};
use fio_app::lens_water::MAX_DROPS;

const SHADER: &str = r#"
// Drops: centre (up), radius, wetness; stretch, 1 for blood. head: count, aspect.
struct Lens { head: vec4<f32>, drops: array<array<vec4<f32>, 2>, 64> };
@group(0) @binding(0) var<uniform> lens: Lens;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
struct LO { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn lens_vs(@builtin(vertex_index) i: u32) -> LO {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return LO(vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0), p);
}
const SOFT: f32 = 0.65;
const OPACITY: f32 = 0.9;
const SIZE: f32 = 1.7;
const BLUR: f32 = 0.03;
const WINE = vec3<f32>(0.62, 3.9, 2.9);
const SHINE = vec3<f32>(0.42, 0.018, 0.045);
const TAPS = array<vec2<f32>, 12>(
    vec2(0.20, 0.00), vec2(-0.27, 0.25), vec2(0.04, -0.44), vec2(0.35, 0.39),
    vec2(-0.58, -0.10), vec2(0.55, -0.35), vec2(-0.20, 0.68), vec2(-0.37, -0.65),
    vec2(0.80, 0.18), vec2(-0.78, 0.38), vec2(0.30, -0.85), vec2(0.38, 0.89));
fn view(at: vec2<f32>) -> vec3<f32> {
    let p = clamp(at, vec2<f32>(0.001), vec2<f32>(0.999));
    return textureSampleLevel(scene, samp, vec2<f32>(p.x, 1.0 - p.y), 0.0).rgb;
}
@fragment fn lens_fs(i: LO) -> @location(0) vec4<f32> {
    let uv = i.uv;
    let aspect = lens.head.y;
    var at = uv;
    var shade = 1.0;
    var shine = 0.0;
    var glint = 0.0;
    var cover = 0.0;
    var blood = 0.0;
    var deep = 0.0;
    for (var k = 0; k < i32(lens.head.x); k++) {
        let c = lens.drops[k][0];
        let s = lens.drops[k][1].x;
        let R = max(c.z, 1.0e-4) * SIZE;
        var d = uv - c.xy;
        d.x *= aspect;
        // Long while it runs, narrower above, wider at the bottom.
        d.y = (d.y - R * (s - 1.0) * 0.5) / s;
        d.x *= 1.0 + (0.16 + 0.5 * (s - 1.0)) * clamp(d.y / R, -1.0, 1.0);
        let r = length(d) / R;
        if (r >= 1.0 + SOFT * 0.3) { continue; }
        // (Blood grows thinner as it dries, not paler.)
        let red = lens.drops[k][1].y;
        let a = pow(max(c.w, 0.0), mix(1.0, 0.4, min(red, 1.0))) * OPACITY * (1.0 - smoothstep(1.0 - SOFT, 1.0 + SOFT * 0.3, r));
        let rr = min(r, 1.0);
        let h = sqrt(1.0 - rr * rr);
        var look = -(d / R) * (0.30 - 0.12 * h);
        look.x /= aspect;
        at = mix(at, c.xy + look, a);
        cover = max(cover, a);
        blood = mix(blood, red, a);
        deep = mix(deep, h, a);
        let below = clamp(-d.y / R, -1.0, 1.0);
        shade *= mix(1.0, 1.0 - 0.32 * smoothstep(0.0, 1.0, -below), a);
        shine += a * (0.08 + 0.30 * smoothstep(-0.3, 0.9, below));
        let hl = d / R - vec2<f32>(-0.30, 0.42);
        glint += a * 0.12 * exp(-dot(hl, hl) * 8.0);
    }
    if (cover <= 0.0) { discard; }
    var seen = view(at);
    for (var t = 0; t < 12; t++) {
        var taps = TAPS;
        seen += view(at + taps[t] * vec2<f32>(BLUR / aspect, BLUR));
    }
    seen /= 13.0;
    // Blood is the same water, wine red: it lets less light through, of the red
    // the most, and the deeper it is the less (owner, 2026-12-29).
    // What shines through it is red too, and only its glint is white.
    let tint = exp(-WINE * (0.55 + 0.9 * deep) * blood);
    let lit = seen * shade * tint + shine * mix(vec3<f32>(1.0), SHINE, min(blood, 1.0)) + glint * (1.0 + 0.7 * min(blood, 1.0));
    return vec4<f32>(mix(view(uv), lit, cover), 1.0);
}
"#;

/// The pass's objects, made for the first wet frame.
pub struct Lens {
    pipe: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    samp: wgpu::Sampler,
    drops: wgpu::Buffer,
    /// The view's copy, and what binds it.
    copy: Option<(wgpu::Texture, wgpu::BindGroup)>,
}

impl Lens {
    pub fn new(d: &wgpu::Device, format: wgpu::TextureFormat) -> Lens {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lens water"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lens water"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let pipe_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lens water"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lens water"),
            layout: Some(&pipe_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("lens_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("lens_fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Lens {
            pipe,
            layout,
            samp: d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("lens water"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            drops: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lens water"),
                size: (16 + MAX_DROPS * 32) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            copy: None,
        }
    }

    /// Draw `rows` over the finished `view`.
    pub fn draw(
        &mut self,
        d: &wgpu::Device,
        q: &crate::uploads::Queue,
        enc: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        rows: &[[f32; 8]],
    ) {
        let target = view.texture();
        let size = target.size();
        if self.copy.as_ref().is_none_or(|(t, _)| t.size() != size) {
            let copy = d.create_texture(&wgpu::TextureDescriptor {
                label: Some("lens water"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: target.format(),
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("lens water"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.drops.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            &copy.create_view(&Default::default()),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.samp),
                    },
                ],
            });
            self.copy = Some((copy, bind));
        }
        let Some((copy, bind)) = &self.copy else {
            return;
        };
        let rows = &rows[..rows.len().min(MAX_DROPS)];
        let mut data = vec![
            rows.len() as f32,
            size.width as f32 / size.height.max(1) as f32,
            0.0,
            0.0,
        ];
        data.extend(rows.iter().flatten());
        q.write_buffer(&self.drops, 0, bytemuck::cast_slice(&data));
        enc.copy_texture_to_texture(target.as_image_copy(), copy.as_image_copy(), size);
        let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
            label: Some("lens water"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, bind, &[]);
        pass.draw_list(0..3, 0..1);
    }
}
