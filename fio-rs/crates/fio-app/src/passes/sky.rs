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
//!
//! A map with clouds (`fio_app::clouds`) has the same triangle drawn by
//! `clouds_fs` instead: the panorama over the clear colour, or that alone
//! where the map has none, and the clouds over it. The cube map's alpha is
//! how much of the picture is sky: a skyline stands before them.

use crate::multisample::Sampled;
use fio_app::drawn::{Begin as _, Draw as _};
use std::collections::HashMap;

use fio_app::brush_shapes::Display;

use super::atmosphere::{CLOUD_SKY_WGSL, CLOUD_WGSL};
use super::{Both, Build, ScenePass, SkyShare, Stage, Sync, View};

/// One panorama on the GPU.
struct Held {
    /// Its alpha says where it is sky.
    measured: bool,
    /// The equirectangular picture (the water's reflection reads it).
    pano: wgpu::TextureView,
    cube: wgpu::TextureView,
}

pub struct Sky {
    face_pipe: crate::later::RenderPipeline,
    face_layout: wgpu::BindGroupLayout,
    pano_samp: wgpu::Sampler,
    /// The sky; and with the cloud layer, whose group has the clouds' noise
    /// too.
    pipes: Both<[Sampled; 2]>,
    cloud_layout: wgpu::BindGroupLayout,
    /// While there are clouds: what they are drawn with.
    cloud_bind: Option<wgpu::BindGroup>,
    /// The clouds' noise it was made with.
    noise: Option<wgpu::TextureView>,
    /// Stands in for the panorama of a map with clouds and none.
    no_cube: Option<wgpu::TextureView>,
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
    /// `(sky version, panoramas version, procedural, clouds)` taken.
    seen: Option<(u64, u64, bool, Option<fio_app::clouds::Clouds>)>,
    /// The width of the cube maps held.
    size: u32,
    /// Advanced draws a procedural sky instead (passes/atmosphere.rs).
    procedural: bool,
    /// Moves when what the pass draws changes.
    version: u64,
}

fn pipes(
    b: &Build<'_>,
    own_layout: &wgpu::BindGroupLayout,
    cloud_layout: &wgpu::BindGroupLayout,
) -> [Sampled; 2] {
    // (Advanced's prelude has the first already.)
    let sky_wgsl: fn() -> String = match b.hd {
        true => || format!("{CLOUD_SKY_WGSL}{SHADER}"),
        false => || format!("{CLOUD_WGSL}{CLOUD_SKY_WGSL}{SHADER}"),
    };
    let module = b.module("sky", &sky_wgsl());
    let layout = b.layout("sky", &[own_layout]);
    // Without the lights' group: Classic keeps to 16 textures a shader.
    let over_layout = b
        .device
        .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("clouds"),
            bind_group_layouts: &[
                Some(b.groups[0]),
                Some(b.groups[1]),
                None,
                Some(cloud_layout),
            ],
            immediate_size: 0,
        });
    // Mixed over the clear colour by a constant (the fade's opacity);
    // at 1 that is the sky exactly.
    let mix = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Constant,
        dst_factor: wgpu::BlendFactor::OneMinusConstant,
        operation: wgpu::BlendOperation::Add,
    };
    [("sky_fs", &layout), ("clouds_fs", &over_layout)].map(|(entry, layout)| {
        Sampled::new(
            b.device,
            b.again("sky", sky_wgsl),
            &crate::later::RenderPipelineDescriptor {
                label: Some("sky"),
                layout: Some(layout),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("sky_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some(&b.fs(entry)),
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
            },
        )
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
        let entries = [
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
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ];
        let group = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let own_layout = group("sky", &entries[..4]);
        let cloud_layout = group("clouds", &entries);
        Sky {
            face_pipe,
            face_layout,
            pano_samp,
            pipes: Both::new(pipes(b, &own_layout, &cloud_layout)),
            cloud_layout,
            cloud_bind: None,
            noise: None,
            no_cube: None,
            own_layout,
            cube_samp,
            params: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sky"),
                size: 64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            held: HashMap::new(),
            bind: None,
            share,
            shared: String::new(),
            opacity: 0.0,
            seen: None,
            size: 0,
            procedural: false,
            version: 0,
        }
    }

    /// Upload panorama `p` and draw its cube map (`_load_background_image`
    /// / `_sky_upload`, `_build_sky_cube`).
    fn upload(
        &self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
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
        let cube = cube(device, size);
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
            let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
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
            pass.draw_list(0..3, face..face + 1);
        }
        queue.submit([enc.finish()]);
        let cube = cube.create_view(&CUBE_VIEW);
        Held {
            measured: p.clouds.is_some(),
            pano: pano.create_view(&Default::default()),
            cube,
        }
    }
}

/// The light of a map without a picture: its share alone is used.
const PLAIN: fio_app::clouds::Light = fio_app::clouds::Light {
    lit: [0.0; 3],
    dark: [0.0; 3],
    sun: [0.0, 1.0, 0.0],
    most: 1.0,
};

/// A cube map of `size` texels a face.
fn cube(device: &wgpu::Device, size: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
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
    })
}

/// The whole of one.
const CUBE_VIEW: wgpu::TextureViewDescriptor<'static> = wgpu::TextureViewDescriptor {
    label: None,
    format: None,
    dimension: Some(wgpu::TextureViewDimension::Cube),
    usage: None,
    aspect: wgpu::TextureAspect::All,
    base_mip_level: 0,
    mip_level_count: None,
    base_array_layer: 0,
    array_layer_count: None,
};

/// The cube map's texels (`GL_RGBA8`; alpha: how much of it is sky, where
/// clouds asked).
const CUBE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl ScenePass for Sky {
    fn name(&self) -> &'static str {
        "sky"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        let made = b.map(|b| pipes(b, &self.own_layout, &self.cloud_layout));
        self.pipes.set_advanced(made);
    }

    /// The panoramas the sky holds (uploaded when one arrives, let go when
    /// nothing wants it), and this frame's base, fade and opacity.
    fn sync(&mut self, s: &mut Sync<'_>) {
        let sky = &s.scene.sky;
        let look = &s.scene.look;
        let clouds = look.clouds.filter(|c| c.set);
        let size = sky.cube_size();
        if self.size != size {
            // (Settings > Advanced: every cube map again, at the new size.)
            self.size = size;
            self.held.clear();
            self.seen = None;
        }
        let key = (
            sky.version,
            sky.panoramas.version,
            look.atmosphere.is_some(),
            clouds,
        );
        let same = clouds.is_none() || self.noise.as_ref() == Some(s.clouds);
        if same && self.seen == Some(key) {
            return;
        }
        self.seen = Some(key);
        self.noise = clouds.map(|_| s.clouds.clone());
        self.procedural = key.2;
        self.version += 1;
        let frame = &sky.frame;
        // The panoramas held: those the sky still has, plus any that came.
        self.held.retain(|p, _| sky.panoramas.get(p).is_some());
        for path in [&frame.base, &frame.next] {
            if path.is_empty() {
                continue;
            }
            if let Some(p) = sky.panoramas.get(path) {
                match self.held.get(path) {
                    Some(h) if h.measured || p.clouds.is_none() => continue,
                    // Here again, with where it is sky: let go of the first.
                    Some(_) if *path == self.shared => self.shared.clear(),
                    _ => {}
                }
                let held = self.upload(s.device, s.queue, p, size);
                s.uploaded += p.rgba.len();
                self.held.insert(path.clone(), held);
            }
        }
        self.opacity = frame.opacity;
        self.bind = None;
        self.cloud_bind = None;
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
        let base = self.held.get(&frame.base).filter(|_| frame.opacity > 0.0);
        let next = self.held.get(&frame.next).filter(|_| frame.blend > 0.0);
        let blend = if next.is_some() { frame.blend } else { 0.0 };
        // The clouds wait for a picture's measure.
        let measured = [base, next].iter().flatten().all(|h| h.measured);
        let clouds = clouds.filter(|_| measured);
        if base.is_none() && clouds.is_none() {
            return;
        }
        let mut params = [0.0f32; 16];
        params[0] = blend;
        if let Some(c) = clouds {
            let light = |h: Option<&Held>, path: &String| {
                h.and_then(|_| sky.panoramas.get(path))
                    .and_then(|p| p.clouds)
            };
            let mut l = light(base, &frame.base).unwrap_or(PLAIN);
            if let Some(to) = light(next, &frame.next) {
                l = l.mix(&to, f64::from(blend));
            }
            // (The clouds over a plain background take its colour, in the
            // shader; the picture's light comes with its opacity.)
            let from_picture = base.is_some() && !c.sun_set;
            let sun = if from_picture { l.sun } else { c.sun };
            params[1] = if base.is_some() { frame.opacity } else { 0.0 };
            params[2] = l.most as f32;
            for (k, row) in [sun, l.lit, l.dark].iter().enumerate() {
                (0..3).for_each(|i| params[4 + k * 4 + i] = row[i] as f32);
            }
        }
        s.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        s.uploaded += 64;
        let bind = |label, layout, base: &wgpu::TextureView, noise: Option<&wgpu::TextureView>| {
            let view = wgpu::BindingResource::TextureView;
            let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            let mut entries = vec![
                entry(0, view(base)),
                entry(1, view(next.map_or(base, |h| &h.cube))),
                entry(2, wgpu::BindingResource::Sampler(&self.cube_samp)),
                entry(3, self.params.as_entire_binding()),
            ];
            entries.extend(noise.map(|n| entry(4, view(n))));
            s.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &entries,
            })
        };
        let plain = base.map(|h| bind("sky", &self.own_layout, &h.cube, None));
        let over = clouds.map(|_| {
            let none = &mut self.no_cube;
            let cube = base.map_or_else(
                || &*none.get_or_insert_with(|| cube(s.device, 1).create_view(&CUBE_VIEW)),
                |h| &h.cube,
            );
            bind("clouds", &self.cloud_layout, cube, Some(s.clouds))
        });
        self.bind = plain;
        self.cloud_bind = over;
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Sky]
    }

    fn free_samples(&mut self) {
        self.pipes.all_mut().flatten().for_each(Sampled::free);
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        if view.hd && self.procedural {
            return;
        }
        // (Wireframe's black has no clouds.)
        let over = self.cloud_bind.as_ref();
        let over = over.filter(|_| view.display != Display::Wireframe);
        let [sky, clouded] = self.pipes.of(view.hd);
        let (pipe, bind, opacity) = match (over, &self.bind) {
            // It lays the picture over the clear colour itself.
            (Some(bind), _) => (clouded, bind, 1.0),
            (None, Some(bind)) => (sky, bind, self.opacity),
            (None, None) => return,
        };
        pass.set_pipeline(pipe.at(view.samples));
        let o = f64::from(opacity);
        pass.set_blend_constant(wgpu::Color {
            r: o,
            g: o,
            b: o,
            a: o,
        });
        pass.set_bind_group(3, bind, &[]);
        pass.draw_list(0..3, 0..1);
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
    return textureSampleLevel(pano, pano_samp, panorama_uv(normalize(d)), 0.0);
}
"#;

const SHADER: &str = r#"
// `void_background.vert`: one triangle at the far plane; each vertex its
// view direction (the view's forward, right and up scaled by the
// projection's own, read from `u.vp`'s rows), interpolated exactly.
@group(3) @binding(0) var sky_a: texture_cube<f32>;
@group(3) @binding(1) var sky_b: texture_cube<f32>;
@group(3) @binding(2) var sky_samp: sampler;
// how.x: how far the next panorama has faded in. For the clouds: how.y the
// panorama's opacity, how.z how much they cover at most, toward the sun,
// their light and their underside.
struct SkyP { how: vec4<f32>, sun: vec4<f32>, lit: vec4<f32>, dark: vec4<f32> };
@group(3) @binding(3) var<uniform> sky_p: SkyP;
@group(3) @binding(4) var sky_clouds: texture_2d<f32>;
fn sky_texel(uv: vec2<f32>, lod: f32) -> vec4<f32> { return textureSampleLevel(sky_clouds, samp, uv, lod); }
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
    if (sky_p.how.x <= 0.0) { return a; }
    return mix(a, b, clamp(sky_p.how.x, 0.0, 1.0));
}
@fragment fn sky_fs(i: SkyO) -> @location(0) vec4<f32> {
    return vec4<f32>(sky_colour(i.dir), 1.0);
}
@fragment fn sky_fs_hd(i: SkyO) -> @location(0) vec4<f32> {
    return vec4<f32>(display_to_scene(sky_colour(i.dir)), 1.0);
}
// The sky with the cloud layer, as display colour: over the clear colour
// the clouds take their light from it, over a panorama from the picture
// (`fio_app::clouds::measure`), and stay behind its skyline.
fn clouded_sky(dir: vec3<f32>) -> vec3<f32> {
    let d = normalize(dir);
    let pixel = length(dpdx(d));
    var sky = u.fog_col.rgb;
    let bright = dot(sky, vec3<f32>(0.2126, 0.7152, 0.0722));
    var lit = mix(sky, vec3<f32>(1.0), mix(0.10, 0.90, smoothstep(0.0, 0.55, bright)));
    var dark = 0.55 * sky + 0.30 * lit;
    var most = 0.40 + 0.55 * smoothstep(0.0, 0.35, bright);
    let there = sky_p.how.y;
    if (there > 0.0) {
        var p = textureSample(sky_a, sky_samp, dir);
        if (sky_p.how.x > 0.0) { p = mix(p, textureSample(sky_b, sky_samp, dir), sky_p.how.x); }
        sky = mix(sky, p.rgb, there);
        lit = mix(lit, sky_p.lit.rgb, there);
        dark = mix(dark, sky_p.dark.rgb, there);
        most = mix(most, sky_p.how.z * p.a, there);
    }
    let c = CloudLayer(u.cloud, vec4<f32>(u.cloud_off.xyw, most),
        vec4<f32>(sky_p.sun.xyz, 0.2), vec4<f32>(lit, 0.0), vec4<f32>(dark, 0.0));
    return clouds_over(sky, d, u.cam.xyz, pixel, c).rgb;
}
@fragment fn clouds_fs(i: SkyO) -> @location(0) vec4<f32> {
    return vec4<f32>(clouded_sky(i.dir), 1.0);
}
@fragment fn clouds_fs_hd(i: SkyO) -> @location(0) vec4<f32> {
    return vec4<f32>(display_to_scene(clouded_sky(i.dir)), 1.0);
}
"#;
