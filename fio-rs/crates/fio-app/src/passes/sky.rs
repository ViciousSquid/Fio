//! The sky pass (`_draw_background_image(behind=True)`, Classic and
//! Advanced): the map's panorama at infinite distance, behind what the
//! opaque world left uncovered.
//!
//! Each panorama is uploaded once (`fio_app::sky` decodes it off the
//! frame's thread) as Python holds it: the equirectangular picture (linear,
//! repeat across, clamped at the poles; the water reflects it) and the same
//! sky as a cube map of `[Renderer] sky_cubemap_size` texels a face, drawn
//! from it once by `sky_cube.frag` (`_build_sky_cube`). The sky itself is
//! one triangle at the far plane whose vertices carry their view
//! directions; a pixel reads the cube map (`void_background`), or both cube
//! maps while a sky cycle fades one panorama into the next
//! (`void_background_blend`), mixed over the clear colour by the fade's
//! opacity (`sky_blend._sky_blend_on`). Advanced writes the display colour
//! as the scene light the tone curve brings back (`hdr.classic_source`).

use std::collections::HashMap;

use super::{Both, Build, ScenePass, SkyShare, Stage, Sync, View};

/// One panorama on the GPU.
struct Held {
    /// The equirectangular picture (the water's reflection reads it).
    pano: wgpu::TextureView,
    cube: wgpu::TextureView,
}

pub struct Sky {
    face_pipe: crate::later::RenderPipeline,
    face_layout: wgpu::BindGroupLayout,
    pano_samp: wgpu::Sampler,
    pipe: Both<crate::later::RenderPipeline>,
    own_layout: wgpu::BindGroupLayout,
    cube_samp: wgpu::Sampler,
    params: wgpu::Buffer,
    held: HashMap<String, Held>,
    bind: Option<wgpu::BindGroup>,
    /// The base panorama, handed to the passes that reflect it.
    share: std::sync::Arc<std::sync::Mutex<SkyShare>>,
    /// The panorama `share` holds.
    shared: String,
    opacity: f32,
    /// `(sky version, panoramas version)` taken.
    seen: Option<(u64, u64, bool)>,
    /// Advanced draws a procedural sky instead (passes/atmosphere.rs).
    procedural: bool,
    /// Moves when what the pass draws changes.
    version: u64,
}

fn pipe(b: &Build<'_>, own_layout: &wgpu::BindGroupLayout) -> crate::later::RenderPipeline {
    let module = b.module("sky", SHADER);
    let layout = b.layout("sky", &[own_layout]);
    // Mixed over the clear colour by a constant (the fade's opacity);
    // at 1 that is the sky exactly.
    let mix = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Constant,
        dst_factor: wgpu::BlendFactor::OneMinusConstant,
        operation: wgpu::BlendOperation::Add,
    };
    b.device
        .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("sky"),
            layout: Some(&layout),
            vertex: crate::later::VertexState {
                module: &module,
                entry_point: Some("sky_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(crate::later::FragmentState {
                module: &module,
                entry_point: Some(&b.fs("sky_fs")),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: b.format,
                    blend: Some(wgpu::BlendState {
                        color: mix,
                        alpha: mix,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            // At the far plane: drawn where the depth is still as
            // cleared (GL_LEQUAL), never written.
            depth_stencil: Some(b.depth(false)),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
}

impl Sky {
    pub fn new(b: &Build<'_>, share: std::sync::Arc<std::sync::Mutex<SkyShare>>) -> Sky {
        let d = b.device;
        // The cube map's faces, from the panorama (sky_cube.vert / .frag).
        let face_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky face"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let face_module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky face"),
            source: wgpu::ShaderSource::Wgsl(FACE_SHADER.into()),
        });
        let face_pipe = d.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("sky face"),
            layout: Some(&d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("sky face"),
                bind_group_layouts: &[Some(&face_layout)],
                immediate_size: 0,
            })),
            vertex: crate::later::VertexState {
                module: &face_module,
                entry_point: Some("face_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(crate::later::FragmentState {
                module: &face_module,
                entry_point: Some("face_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: CUBE_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        // GL_LINEAR, repeat across (S), clamped at the poles (T).
        let pano_samp = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky panorama"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let cube_samp = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky cube"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let cube_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::Cube,
                multisampled: false,
            },
            count: None,
        };
        let own_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky"),
            entries: &[
                cube_entry(0),
                cube_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        Sky {
            face_pipe,
            face_layout,
            pano_samp,
            pipe: Both::new(pipe(b, &own_layout)),
            own_layout,
            cube_samp,
            params: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sky"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            held: HashMap::new(),
            bind: None,
            share,
            shared: String::new(),
            opacity: 0.0,
            seen: None,
            procedural: false,
            version: 0,
        }
    }

    /// Upload panorama `p` and draw its cube map (`_load_background_image`
    /// / `_sky_upload`, `_build_sky_cube`).
    fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        p: &fio_app::sky::Panorama,
        size: u32,
    ) -> Held {
        // (No wider than the card's pictures: `card::Classic`.)
        let most = device.limits().max_texture_dimension_2d;
        let (width, height, rgba) = fio_app::card::within(p.width, p.height, &p.rgba, most);
        let size = size.min(most);
        let pano = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky panorama"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            pano.as_image_copy(),
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            pano.size(),
        );
        let cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky cube"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CUBE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky face"),
            layout: &self.face_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &pano.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.pano_samp),
                },
            ],
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("sky cube"),
        });
        for face in 0..6u32 {
            let view = cube.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: face,
                array_layer_count: Some(1),
                ..Default::default()
            });
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sky cube face"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.face_pipe);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, face..face + 1);
        }
        queue.submit([enc.finish()]);
        let cube = cube.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        Held {
            pano: pano.create_view(&Default::default()),
            cube,
        }
    }
}

/// The cube map's texels (`GL_RGBA8`).
const CUBE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl ScenePass for Sky {
    fn name(&self) -> &'static str {
        "sky"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.pipe.set_advanced(b.map(|b| pipe(b, &self.own_layout)));
    }

    /// The panoramas the sky holds (uploaded when one arrives, let go when
    /// nothing wants it), and this frame's base, fade and opacity.
    fn sync(&mut self, s: &mut Sync<'_>) {
        let sky = &s.scene.sky;
        let key = (
            sky.version,
            sky.panoramas.version,
            s.scene.look.atmosphere.is_some(),
        );
        if self.seen == Some(key) {
            return;
        }
        self.seen = Some(key);
        self.procedural = key.2;
        self.version += 1;
        let frame = &sky.frame;
        let size = sky.cube_size();
        // The panoramas held: those the sky still has, plus any that came.
        self.held.retain(|p, _| sky.panoramas.get(p).is_some());
        for path in [&frame.base, &frame.next] {
            if path.is_empty() || self.held.contains_key(path) {
                continue;
            }
            if let Some(p) = sky.panoramas.get(path) {
                let held = self.upload(s.device, s.queue, p, size);
                s.uploaded += p.rgba.len();
                self.held.insert(path.clone(), held);
            }
        }
        self.opacity = frame.opacity;
        self.bind = None;
        // The base panorama, whatever its fade: what the water reflects.
        let base_held = self.held.contains_key(&frame.base);
        let shared = if base_held {
            frame.base.clone()
        } else {
            String::new()
        };
        if shared != self.shared {
            let mut share = self.share.lock().expect("sky share");
            share.pano = self.held.get(&shared).map(|h| h.pano.clone());
            share.version += 1;
            self.shared = shared;
        }
        let Some(base) = self.held.get(&frame.base).filter(|_| frame.opacity > 0.0) else {
            return;
        };
        let next = self.held.get(&frame.next).filter(|_| frame.blend > 0.0);
        let blend = if next.is_some() { frame.blend } else { 0.0 };
        s.queue.write_buffer(
            &self.params,
            0,
            bytemuck::cast_slice(&[blend, 0.0, 0.0, 0.0]),
        );
        s.uploaded += 16;
        self.bind = Some(s.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky"),
            layout: &self.own_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&base.cube),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&next.unwrap_or(base).cube),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.cube_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.params.as_entire_binding(),
                },
            ],
        }));
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Sky]
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let Some(bind) = self.bind.as_ref().filter(|_| !(view.hd && self.procedural)) else {
            return;
        };
        pass.set_pipeline(self.pipe.of(view.hd));
        let o = self.opacity as f64;
        pass.set_blend_constant(wgpu::Color {
            r: o,
            g: o,
            b: o,
            a: o,
        });
        pass.set_bind_group(3, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// `sky_cube.vert` / `sky_cube.frag`: face `instance_index` of the cube map
/// (`GL_TEXTURE_CUBE_MAP_POSITIVE_X + face`, GL's face convention), each
/// texel the panorama in its direction (`panoramaUV`). GL's texel row 0 is
/// at the bottom of its framebuffer, wgpu's at the top: `uv.y` runs down
/// here so that each row holds what GL's does.
const FACE_SHADER: &str = r#"
@group(0) @binding(0) var pano: texture_2d<f32>;
@group(0) @binding(1) var pano_samp: sampler;
struct FO { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) @interpolate(flat) face: u32 };
@vertex fn face_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) face: u32) -> FO {
    var p = vec2<f32>(-1.0, -1.0);
    if (vi == 1u) { p = vec2<f32>(3.0, -1.0); } else if (vi == 2u) { p = vec2<f32>(-1.0, 3.0); }
    var o: FO;
    o.pos = vec4<f32>(p, 0.0, 1.0);
    o.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    o.face = face;
    return o;
}
const PANORAMA_PI: f32 = 3.14159265358979;
fn panorama_uv(dir: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(atan2(dir.x, -dir.z) / (2.0 * PANORAMA_PI) + 0.5,
                     0.5 - asin(clamp(dir.y, -1.0, 1.0)) / PANORAMA_PI);
}
@fragment fn face_fs(i: FO) -> @location(0) vec4<f32> {
    let st = i.uv * 2.0 - 1.0;
    var d: vec3<f32>;
    switch (i.face) {
        case 0u: { d = vec3<f32>(1.0, -st.y, -st.x); }
        case 1u: { d = vec3<f32>(-1.0, -st.y, st.x); }
        case 2u: { d = vec3<f32>(st.x, 1.0, st.y); }
        case 3u: { d = vec3<f32>(st.x, -1.0, -st.y); }
        case 4u: { d = vec3<f32>(st.x, -st.y, 1.0); }
        default: { d = vec3<f32>(-st.x, -st.y, -1.0); }
    }
    return vec4<f32>(textureSampleLevel(pano, pano_samp, panorama_uv(normalize(d)), 0.0).rgb, 1.0);
}
"#;

const SHADER: &str = r#"
// `void_background.vert`: one triangle at the far plane; each vertex its
// view direction (the view's forward, right and up scaled by the
// projection's own, read from `u.vp`'s rows), interpolated exactly.
@group(3) @binding(0) var sky_a: texture_cube<f32>;
@group(3) @binding(1) var sky_b: texture_cube<f32>;
@group(3) @binding(2) var sky_samp: sampler;
// x: how far the next panorama has faded in.
@group(3) @binding(3) var<uniform> sky_p: vec4<f32>;
struct SkyO { @builtin(position) pos: vec4<f32>, @location(0) dir: vec3<f32> };
@vertex fn sky_vs(@builtin(vertex_index) vi: u32) -> SkyO {
    var p = vec2<f32>(-1.0, -1.0);
    if (vi == 1u) { p = vec2<f32>(3.0, -1.0); } else if (vi == 2u) { p = vec2<f32>(-1.0, 3.0); }
    let sx = length(vec3<f32>(u.vp[0][0], u.vp[1][0], u.vp[2][0]));
    let sy = length(vec3<f32>(u.vp[0][1], u.vp[1][1], u.vp[2][1]));
    let right = u.right.xyz;
    let up = u.up.xyz;
    var o: SkyO;
    o.dir = cross(up, right) + right * (p.x / sx) + up * (p.y / sy);
    o.pos = vec4<f32>(p, 1.0, 1.0);
    return o;
}
// `void_background.frag` (one cube map) or `void_background_blend.frag`.
fn sky_colour(d: vec3<f32>) -> vec3<f32> {
    let a = textureSample(sky_a, sky_samp, d).rgb;
    let b = textureSample(sky_b, sky_samp, d).rgb;
    if (sky_p.x <= 0.0) { return a; }
    return mix(a, b, clamp(sky_p.x, 0.0, 1.0));
}
@fragment fn sky_fs(i: SkyO) -> @location(0) vec4<f32> {
    return vec4<f32>(sky_colour(i.dir), 1.0);
}
@fragment fn sky_fs_hd(i: SkyO) -> @location(0) vec4<f32> {
    return vec4<f32>(display_to_scene(sky_colour(i.dir)), 1.0);
}
"#;
