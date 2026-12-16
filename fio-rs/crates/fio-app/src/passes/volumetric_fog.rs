//! Volumetric fog (`r_fogvolumetric`): conventional raymarching through a
//! GPU 3D texture of the fog's density (`fio_app::fog_field`, made and
//! stepped on the CPU at 20 Hz).
//!
//! * **Upload.** The field is copied into a `64x32x64` `R8Unorm` 3D texture
//!   (trilinear sampler) with `queue.write_texture` only when its
//!   `version` moved: a frame between two steps uploads nothing. While the
//!   toggle is off the scene holds no field, so this pass holds no texture,
//!   names no depth stage and draws nothing: the view is drawn exactly as
//!   without it.
//! * **March.** After the opaque world, the sky and the decals (a hook
//!   before [`Stage::Effects`] reading the depth, [`ScenePass::reads`]), a
//!   full-screen pass at half
//!   resolution: each pixel's ray from the eye, clipped to the field's box
//!   and stopped at the scene's depth (the world position rebuilt from the
//!   depth buffer; the sky's ray runs to the far plane, so to the box's
//!   far face), sampled [`STEPS`] times from a per-pixel jittered start
//!   (interleaved gradient noise, so no banding). Per step
//!   `alpha = 1 - exp(-sigma_t * rho * ds)`, composited front to back
//!   (`colour += T * alpha * light`, `T *= 1 - alpha`), stopping when `T`
//!   is below 0.01 (`fog_field::march` is the same on the CPU).
//! * **Light.** The fog colour plus the ambient (the light the medium holds
//!   everywhere, so thick fog looks like the distance fog), and the lamps'
//!   light, baked (owner's choice, for speed): each cell of the field takes
//!   the point lights of its light-grid cell, their colour and level with
//!   the surfaces' `(1 - d / r)^2` fall-off, summed into one 3D texture,
//!   and the light-weighted mean direction to them into another
//!   (`fio_app::fog_field::bake_lamps`). The bake is drawn again only when
//!   a light, the field's box or the renderer changed, never per step or
//!   per frame. The march then reads two textures a step instead of
//!   walking the lamps, and scatters the baked light with one
//!   Henyey-Greenstein lobe about the mean direction, its `g` scaled by the
//!   mean's length (`fog_field::baked_scatter`): one lamp glows as before
//!   (forward scattering: a lamp seen through the fog glows), lamps on
//!   different sides of a cell a little less sharply. Classic in
//!   display units, its in-scattered light rolled off smoothly above 0.6 so
//!   a hot halo never clips to a flat disc; Advanced in scene light (the lamps' decoded radiance,
//!   as `fs_hd`), into the HDR target before tone mapping. Light volumes
//!   (fill light for surfaces) and lamp shadows are not in the fog yet.
//!   Advanced's sun is, unbaked: its colour scattered by the same phase at
//!   each step, as far as its shadow map (passes/sun_map.rs) lets it reach.
//! * **Upsample.** A full-resolution pass blends the half-resolution
//!   result over the view (`colour * T + light`), each pixel weighting its
//!   four nearest march pixels by distance and by how close their depth is
//!   to its own, so fog does not bleed across silhouettes.
//!
//! Translucent things (sprites, glass, water) draw after it, over the fog.

use fio_app::fog_field::{FogField, NX, NY, NZ, PHASE_G, SIGMA_T, STEPS};

use super::{Build, Read, Reads, ScenePass, Stage, Sync, View};

/// The march's target: in-scattered light and transmittance.
const MARCH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// How much a lamp lights the fog (the medium's albedo, so to speak):
/// Classic in display units, where a lit surface is `colour * level * att`
/// and a halo wants a little more; Advanced in scene light, where a surface
/// reflects about its albedo (0.2..0.5) of a lamp's radiance, so the fog
/// takes as much as a pale wall (more, and the whole lamp's radius turns
/// into a grey veil after tone mapping).
const LIGHT_GAIN: f32 = 1.5;
const LIGHT_GAIN_HD: f32 = 0.4;

/// The baked lamps' textures (both `NX x NY x NZ`, `LIT_FORMAT`): the
/// light, and the mean direction with the total luminance in alpha.
const LIT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// What the baked lamps were drawn from: the scene's light versions, the
/// field's box (its bits) and the renderer (Advanced bakes scene light).
type LitKey = ((u64, u64, u64), [u32; 6], bool);

/// The half-resolution target and the bind groups made for one view size.
struct Half {
    key: [u32; 2],
    view: wgpu::TextureView,
    march: wgpu::BindGroup,
    composite: wgpu::BindGroup,
}

pub struct VolumetricFog {
    march_classic: wgpu::RenderPipeline,
    march_hd: wgpu::RenderPipeline,
    composite_classic: wgpu::RenderPipeline,
    composite_hd: wgpu::RenderPipeline,
    bake_classic: wgpu::RenderPipeline,
    bake_hd: wgpu::RenderPipeline,
    bake_bind: wgpu::BindGroup,
    march_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    ubuf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// The density texture, while the field exists.
    volume: Option<wgpu::TextureView>,
    /// The baked lamps (light, mean direction), made with the density
    /// texture, and what they were last baked from.
    lit: Option<[wgpu::TextureView; 2]>,
    lit_key: Option<LitKey>,
    /// The scene's light versions, read at sync.
    lights_seen: (u64, u64, u64),
    /// The field's version uploaded, and its box (low corner, size).
    seen: Option<u64>,
    box_lo: [f32; 3],
    box_size: [f32; 3],
    half: Option<Half>,
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

fn uniform() -> wgpu::BindingType {
    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }
}

fn texture(sample_type: wgpu::TextureSampleType, view_dimension: wgpu::TextureViewDimension) -> wgpu::BindingType {
    wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: false }
}

impl VolumetricFog {
    pub fn new(b: &Build<'_>) -> VolumetricFog {
        use wgpu::{TextureSampleType as S, TextureViewDimension as D};
        let march_layout = b.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fog march"),
            entries: &[
                entry(0, uniform()),
                entry(1, texture(S::Float { filterable: true }, D::D3)),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                // (The depth is the view's `frame_depth`.)
                entry(3, texture(S::Float { filterable: true }, D::D3)),
                entry(4, texture(S::Float { filterable: true }, D::D3)),
            ],
        });
        let bake_layout = b.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fog bake"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: uniform(),
                count: None,
            }],
        });
        let composite_layout = b.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fog composite"),
            entries: &[
                entry(0, uniform()),
                entry(1, texture(S::Float { filterable: false }, D::D2)),
            ],
        });
        let march_module = b.module("fog march", &format!("{COMMON}{MARCH}"));
        let march_pl = b.layout("fog march", &[&march_layout]);
        let march = |fs: &str| {
            b.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fog march"),
                layout: Some(&march_pl),
                vertex: wgpu::VertexState { module: &march_module, entry_point: Some("fog_vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &march_module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(MARCH_FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        // The bake: a full-screen triangle a slice of the field, its slice
        // the instance, into both baked textures.
        let bake_module = b.module("fog bake", &format!("{COMMON}{}", bake_wgsl()));
        let bake_pl = b.layout("fog bake", &[&bake_layout]);
        let bake = |fs: &str| {
            b.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fog bake"),
                layout: Some(&bake_pl),
                vertex: wgpu::VertexState { module: &bake_module, entry_point: Some("fog_bake_vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &bake_module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(LIT_FORMAT.into()), Some(LIT_FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        // The upsample reads the view's depth (`frame_depth`, group 2).
        let comp_module = b.module("fog composite", &format!("{COMMON}{COMPOSITE}"));
        let comp_pl = b.layout("fog composite", &[&composite_layout]);
        // `colour * T + light`: the march's light as it is, the view's
        // colour times its alpha (the transmittance); the view's alpha kept.
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let composite = |format: wgpu::TextureFormat| {
            b.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fog composite"),
                layout: Some(&comp_pl),
                vertex: wgpu::VertexState { module: &comp_module, entry_point: Some("fog_vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &comp_module,
                    entry_point: Some("composite_fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let ubuf = b.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fog"),
            size: 128,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bake_bind = b.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fog bake"),
            layout: &bake_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        VolumetricFog {
            bake_classic: bake("fog_bake_fs"),
            bake_hd: bake("fog_bake_fs_hd"),
            bake_bind,
            march_classic: march("march_fs"),
            march_hd: march("march_fs_hd"),
            composite_classic: composite(b.scene_format),
            composite_hd: composite(b.hdr_format),
            march_layout,
            composite_layout,
            ubuf,
            sampler: b.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fog density"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            volume: None,
            lit: None,
            lit_key: None,
            lights_seen: (0, 0, 0),
            seen: None,
            box_lo: [0.0; 3],
            box_size: [1.0; 3],
            half: None,
        }
    }

    /// The density texture (made when the field first appears).
    fn volume(device: &wgpu::Device) -> wgpu::TextureView {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("fog density"),
                size: wgpu::Extent3d { width: NX as u32, height: NY as u32, depth_or_array_layers: NZ as u32 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
            .create_view(&Default::default())
    }

    /// The baked lamps' two textures (made with the density texture).
    fn lit(device: &wgpu::Device) -> [wgpu::TextureView; 2] {
        std::array::from_fn(|_| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("fog lamps"),
                    size: wgpu::Extent3d { width: NX as u32, height: NY as u32, depth_or_array_layers: NZ as u32 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D3,
                    format: LIT_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        })
    }

    /// Bake the lamps into the field's cells, one slice a pass (the view's
    /// groups bound for the lights and their grid, the uniform as written
    /// for this frame).
    fn bake(&self, enc: &mut wgpu::CommandEncoder, view: &View<'_>, lit: &[wgpu::TextureView; 2]) {
        fn attach(v: &wgpu::TextureView, z: u32) -> Option<wgpu::RenderPassColorAttachment<'_>> {
            Some(wgpu::RenderPassColorAttachment {
                view: v,
                depth_slice: Some(z),
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })
        }
        for z in 0..NZ as u32 {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fog bake"),
                color_attachments: &[attach(&lit[0], z), attach(&lit[1], z)],
                ..Default::default()
            });
            pass.set_pipeline(if view.hd { &self.bake_hd } else { &self.bake_classic });
            for (i, g) in view.groups.iter().enumerate() {
                pass.set_bind_group(i as u32, *g, &[]);
            }
            pass.set_bind_group(3, &self.bake_bind, &[]);
            pass.draw(0..3, z..z + 1);
        }
    }

    /// The per-view values (`F` in the shaders): the eye and the frustum's
    /// corner rays (each with a forward part of 1), near and far, the box,
    /// the march's constants and the targets' sizes.
    fn uniform(&self, view: &View<'_>, half: [u32; 2]) -> [f32; 32] {
        let cam = view.cam;
        let (f, s, up) = cam.basis();
        let t = (cam.fov_y.to_radians() / 2.0).tan();
        let aspect = view.size[0] as f32 / view.size[1] as f32;
        let inv = self.box_size.map(|v| 1.0 / v.max(1e-3));
        let lo = self.box_lo;
        [
            cam.pos[0], cam.pos[1], cam.pos[2], cam.near,
            f[0], f[1], f[2], view.far,
            s[0] * t * aspect, s[1] * t * aspect, s[2] * t * aspect, STEPS as f32,
            up[0] * t, up[1] * t, up[2] * t, SIGMA_T as f32,
            lo[0], lo[1], lo[2], PHASE_G as f32,
            inv[0], inv[1], inv[2], LIGHT_GAIN,
            view.size[0] as f32, view.size[1] as f32, half[0] as f32, half[1] as f32,
            LIGHT_GAIN_HD, 0.0, 0.0, 0.0,
        ]
    }
}

impl ScenePass for VolumetricFog {
    fn name(&self) -> &'static str {
        "volumetric fog"
    }

    /// The density, when the field stepped; nothing between steps. With
    /// the toggle off the texture is let go.
    fn sync(&mut self, s: &mut Sync<'_>) {
        self.lights_seen = (s.scene.lights_version, s.scene.effects.lights_version, s.scene.effects.lamps_version);
        let Some(field): Option<&FogField> = s.scene.volumetric.as_ref() else {
            if self.volume.is_some() {
                self.volume = None;
                self.lit = None;
                self.lit_key = None;
                self.half = None;
                self.seen = None;
            }
            return;
        };
        if self.seen == Some(field.version) {
            return;
        }
        if self.volume.is_none() {
            self.volume = Some(Self::volume(s.device));
            self.lit = Some(Self::lit(s.device));
            self.lit_key = None;
            self.half = None;
        }
        let tex = self.volume.as_ref().expect("made above").texture();
        s.queue.write_texture(
            tex.as_image_copy(),
            &field.data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(NX as u32), rows_per_image: Some(NY as u32) },
            wgpu::Extent3d { width: NX as u32, height: NY as u32, depth_or_array_layers: NZ as u32 },
        );
        self.seen = Some(field.version);
        self.box_lo = field.box_lo.map(|v| v as f32);
        self.box_size = field.box_size.map(|v| v as f32);
        s.uploaded += field.data.len();
    }

    fn key(&self) -> u64 {
        self.seen.unwrap_or(u64::MAX)
    }

    fn stages(&self) -> &'static [Stage] {
        &[]
    }

    fn draw(&self, _stage: Stage, _pass: &mut wgpu::RenderPass<'_>, _view: &View<'_>) {}

    /// After the decals: the depth, and the march and its upsample outside
    /// the view's pass.
    fn reads(&self, r: &mut Reads) {
        if self.volume.is_some() {
            r.before(Stage::Effects, Read::DEPTH | Read::HOOK);
        }
    }

    /// The half-resolution target and bind groups for this view (made
    /// again only when its size changed), and the view's uniform.
    fn prepare(&mut self, enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        let (Some(volume), Some(lit)) = (self.volume.as_ref(), self.lit.as_ref()) else {
            return;
        };
        let size = [view.size[0].div_ceil(2).max(1), view.size[1].div_ceil(2).max(1)];
        let key = view.size;
        if self.half.as_ref().is_none_or(|h| h.key != key) {
            let target = view
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("fog march"),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: MARCH_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let bind = |layout: &wgpu::BindGroupLayout, entries: &[wgpu::BindingResource<'_>]| {
                let entries: Vec<wgpu::BindGroupEntry<'_>> = entries
                    .iter()
                    .enumerate()
                    .map(|(i, r)| wgpu::BindGroupEntry { binding: i as u32, resource: r.clone() })
                    .collect();
                view.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("fog"), layout, entries: &entries })
            };
            use wgpu::BindingResource as R;
            let march = bind(
                &self.march_layout,
                &[
                    self.ubuf.as_entire_binding(),
                    R::TextureView(volume),
                    R::Sampler(&self.sampler),
                    R::TextureView(&lit[0]),
                    R::TextureView(&lit[1]),
                ],
            );
            let composite =
                bind(&self.composite_layout, &[self.ubuf.as_entire_binding(), R::TextureView(&target)]);
            self.half = Some(Half { key, view: target, march, composite });
        }
        view.queue.write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&self.uniform(view, size)));
        // The lamps, baked again only when a light, the box or the renderer
        // changed (the uniform written above holds the box).
        let bits = |v: [f32; 3]| v.map(f32::to_bits);
        let [a, b, c] = bits(self.box_lo);
        let [d, e, f] = bits(self.box_size);
        let key = (self.lights_seen, [a, b, c, d, e, f], view.hd);
        if self.lit_key != Some(key) {
            fio_prof::scope!("fog bake");
            self.bake(enc, view, lit);
            self.lit_key = Some(key);
        }
    }

    fn hook(&self, _stage: Stage, enc: &mut wgpu::CommandEncoder, view: &View<'_>, colour: &wgpu::TextureView) {
        let Some(h) = self.half.as_ref() else { return };
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fog march"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &h.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(if view.hd { &self.march_hd } else { &self.march_classic });
            for (i, g) in view.groups.iter().enumerate() {
                pass.set_bind_group(i as u32, *g, &[]);
            }
            pass.set_bind_group(3, &h.march, &[]);
            pass.draw(0..3, 0..1);
        }
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fog composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: colour,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(if view.hd { &self.composite_hd } else { &self.composite_classic });
        for (i, g) in view.groups.iter().enumerate() {
            pass.set_bind_group(i as u32, *g, &[]);
        }
        pass.set_bind_group(3, &h.composite, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// What both shaders share: the per-view values, the full-screen triangle,
/// depth to distance.
const COMMON: &str = r#"
// eye: camera, near; fwd: forward, far; rx / uy: right and up scaled to the
// frustum's edge, the step count, sigma_t; lo: the box's low corner, the
// phase's g; inv: one over the box's size, Classic's lamp gain; px: the
// view's size, the march's size; k: Advanced's lamp gain.
struct F { eye: vec4<f32>, fwd: vec4<f32>, rx: vec4<f32>, uy: vec4<f32>,
           lo: vec4<f32>, inv: vec4<f32>, px: vec4<f32>, k: vec4<f32> };
@vertex fn fog_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
// The depth buffer's value as distance along the view's forward axis
// (the projection of `Camera::view_proj`: 0 at near, 1 at far).
fn fog_view_depth(d: f32) -> f32 {
    let n = fv.eye.w;
    let f = fv.fwd.w;
    return n * f / (f - d * (f - n));
}
"#;

/// The march (appended to the 3D prelude: `u`, `lights`, `cell_bits`,
/// `display_to_scene`).
const MARCH: &str = r#"
@group(3) @binding(0) var<uniform> fv: F;
@group(3) @binding(1) var density: texture_3d<f32>;
@group(3) @binding(2) var density_samp: sampler;
@group(3) @binding(3) var lit_light: texture_3d<f32>;
@group(3) @binding(4) var lit_dir: texture_3d<f32>;
// Henyey-Greenstein, 1 for an isotropic medium (fog_field::phase_hg).
fn phase_hg(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / pow(max(1.0 + g2 - 2.0 * g * c, 1e-6), 1.5);
}
// Interleaved gradient noise (Jimenez 2014): a per-pixel offset in 0..1
// whose neighbours differ evenly, so the steps' bands break up into a fine
// grain the upsample smooths.
fn fog_jitter(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}
// The baked lamps' light a point of fog scatters along -rd, towards the
// eye (fog_field::baked_scatter): one lobe about the cell's mean direction
// to its lamps, as sharp as that mean is long.
fn fog_lamps(uvw: vec3<f32>, rd: vec3<f32>) -> vec3<f32> {
    let light = textureSampleLevel(lit_light, density_samp, uvw, 0.0).rgb;
    if (all(light <= vec3<f32>(0.0))) { return vec3<f32>(0.0); }
    let d = textureSampleLevel(lit_dir, density_samp, uvw, 0.0);
    let m = d.xyz / max(d.w, 1e-6);
    let len = min(length(m), 1.0);
    var c = 0.0;
    if (len > 1e-6) { c = clamp(dot(rd, m) / len, -1.0, 1.0); }
    return light * phase_hg(c, fv.lo.w * len);
}
// Advanced's sun, as much as reaches a point of fog (one compared tap of
// the sun's shadow map, passes/sun_map.rs) scattered towards the eye.
fn fog_sun(p: vec3<f32>, rd: vec3<f32>) -> vec3<f32> {
    if (u.sun_col.r + u.sun_col.g + u.sun_col.b <= 0.0) { return vec3<f32>(0.0); }
    var seen = 1.0;
    if (u.sun_params.w > 0.0) {
        let clip = u.sun_m * vec4<f32>(p, 1.0);
        let s = vec3<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5, clip.z);
        if (s.x > 0.0 && s.x < 1.0 && s.y > 0.0 && s.y < 1.0 && s.z < 1.0) {
            seen = mix(1.0, textureSampleCompareLevel(sun_map, shadow_cmp, s.xy, s.z), u.sun_params.w);
        }
    }
    return u.sun_col.rgb * seen * phase_hg(dot(rd, u.sun_dir.xyz), fv.lo.w);
}
fn march(pos: vec4<f32>, hd: bool) -> vec4<f32> {
    let full = vec2<i32>(fv.px.xy);
    let src = min(vec2<i32>(pos.xy) * 2, full - 1);
    let d = textureLoad(frame_depth, src, 0);
    let pf = vec2<f32>(src) + 0.5;
    let ndc = vec2<f32>(pf.x / fv.px.x * 2.0 - 1.0, 1.0 - pf.y / fv.px.y * 2.0);
    let dir = fv.fwd.xyz + fv.rx.xyz * ndc.x + fv.uy.xyz * ndc.y;
    let len = length(dir);
    let rd = dir / len;
    // The scene's distance along the ray (the sky: the far plane).
    let t_scene = fog_view_depth(d) * len;
    // The ray in the box.
    let safe = select(rd, vec3<f32>(1e-6), abs(rd) < vec3<f32>(1e-6));
    let inv = 1.0 / safe;
    let lo = fv.lo.xyz;
    let hi = lo + 1.0 / fv.inv.xyz;
    let ta = (lo - fv.eye.xyz) * inv;
    let tb = (hi - fv.eye.xyz) * inv;
    let tn = min(ta, tb);
    let tf = max(ta, tb);
    let start = max(max(max(tn.x, tn.y), tn.z), 0.0);
    let end = min(min(min(tf.x, tf.y), tf.z), t_scene);
    if (end <= start) { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
    let n = u32(fv.rx.w);
    let ds = (end - start) / f32(n);
    // What the medium holds everywhere: the fog colour and the ambient.
    var ambient = u.fog_col.rgb + u.ambient.xyz;
    if (hd) { ambient = display_to_scene(min(ambient, vec3<f32>(1.0))); }
    let sigma_t = fv.uy.w;
    var t = start + ds * fog_jitter(pos.xy);
    var trans = 1.0;
    var colour = vec3<f32>(0.0);
    for (var i = 0u; i < n; i++) {
        let p = fv.eye.xyz + rd * t;
        let uvw = (p - lo) * fv.inv.xyz;
        let rho = textureSampleLevel(density, density_samp, uvw, 0.0).r;
        if (rho > 0.001) {
            let alpha = 1.0 - exp(-sigma_t * rho * ds);
            var light = ambient + fog_lamps(uvw, rd);
            if (hd) { light += fog_sun(p, rd); }
            colour += trans * alpha * light;
            trans *= 1.0 - alpha;
            if (trans < 0.01) { break; }
        }
        t += ds;
    }
    // Classic has no tone curve: a lamp seen through thick fog (the phase
    // peaks at about 7x straight ahead) would clip to a flat white disc.
    // Its light rolls off above a knee instead, smoothly to 1; below the
    // knee (the fog colour, a faint halo) it is untouched. Advanced keeps
    // the light as it is: its tone mapping does this.
    if (!hd) {
        let knee = 0.6;
        let over = max(colour - vec3<f32>(knee), vec3<f32>(0.0));
        colour = min(colour, vec3<f32>(knee)) + (1.0 - knee) * (vec3<f32>(1.0) - exp(-over / (1.0 - knee)));
    }
    return vec4<f32>(colour, trans);
}
@fragment fn march_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return march(pos, false);
}
@fragment fn march_fs_hd(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return march(pos, true);
}
"#;

/// The bake (appended to the 3D prelude: `u`, `lights`, `cell_bits`): each
/// cell of the field its lamps' light and their light-weighted direction
/// (fog_field::bake_lamps), Classic in display units, Advanced in scene
/// light, the lamp gain taken.
fn bake_wgsl() -> String {
    format!(
        r#"
const FOG_N = vec3<f32>({NX}.0, {NY}.0, {NZ}.0);
@group(3) @binding(0) var<uniform> fv: F;
struct BakeVo {{ @builtin(position) pos: vec4<f32>, @location(0) @interpolate(flat) z: u32 }};
struct BakeOut {{ @location(0) light: vec4<f32>, @location(1) dir: vec4<f32> }};
@vertex fn fog_bake_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> BakeVo {{
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return BakeVo(vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0), ii);
}}
fn fog_bake(pos: vec4<f32>, z: u32, hd: bool) -> BakeOut {{
    // The cell's centre: texel (x, y, z) is sampled at (i + 0.5) / N.
    let cell = vec3<f32>(floor(pos.xy), f32(z)) + 0.5;
    let p = fv.lo.xyz + cell / FOG_N / fv.inv.xyz;
    var light = vec3<f32>(0.0);
    var dir = vec3<f32>(0.0);
    var weight = 0.0;
    let bits = cell_bits(p);
    for (var word = 0u; word < 4u; word++) {{
      var b = bits[word];
      while (b != 0u) {{
        let k = i32(word * 32u + firstTrailingBit(b));
        b = b & (b - 1u);
        let a = lights.l[6 * k];
        let r = lights.l[6 * k + 1];
        // Light volumes light surfaces, not the fog.
        if (lights.l[6 * k + 3].w > 0.0) {{ continue; }}
        let to = a.xyz - p;
        let d2 = dot(to, to);
        if (d2 >= lights.l[6 * k + 4].w) {{ continue; }}
        let d = sqrt(d2);
        var att = 1.0 - d / r.w;
        att = att * att;
        var l: vec3<f32>;
        if (hd) {{
            l = lights.l[6 * k + 5].rgb * pow(max(a.w * att, 0.0), 2.2) * fv.k.x;
        }} else {{
            l = r.rgb * (a.w * att * fv.inv.w);
        }}
        let lum = dot(l, vec3<f32>(0.2126, 0.7152, 0.0722));
        light += l;
        dir += lum * (to / max(d, 1e-3));
        weight += lum;
      }}
    }}
    return BakeOut(vec4<f32>(light, 1.0), vec4<f32>(dir, weight));
}}
@fragment fn fog_bake_fs(v: BakeVo) -> BakeOut {{
    return fog_bake(v.pos, v.z, false);
}}
@fragment fn fog_bake_fs_hd(v: BakeVo) -> BakeOut {{
    return fog_bake(v.pos, v.z, true);
}}
"#
    )
}

/// The upsample: the march's four nearest pixels, weighted by distance and
/// by depth, blended `colour * T + light` by the pipeline.
const COMPOSITE: &str = r#"
@group(3) @binding(0) var<uniform> fv: F;
@group(3) @binding(1) var fog_tex: texture_2d<f32>;
@fragment fn composite_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let full = vec2<i32>(fv.px.xy);
    let half_px = vec2<i32>(fv.px.zw);
    let z = fog_view_depth(textureLoad(frame_depth, vec2<i32>(pos.xy), 0));
    let c = pos.xy * 0.5 - 0.5;
    let base = vec2<i32>(floor(c));
    let f = c - floor(c);
    var acc = vec4<f32>(0.0);
    var weight = 0.0;
    var nearest = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    var nearest_dz = 1e30;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let h = clamp(base + vec2<i32>(i, j), vec2<i32>(0), half_px - 1);
            let zn = fog_view_depth(textureLoad(frame_depth, min(h * 2, full - 1), 0));
            let dz = abs(zn - z);
            let wx = select(1.0 - f.x, f.x, i == 1);
            let wy = select(1.0 - f.y, f.y, j == 1);
            let w = (wx * wy + 1e-3) * exp(-dz / (0.02 * z + 1.0));
            let s = textureLoad(fog_tex, h, 0);
            acc += s * w;
            weight += w;
            if (dz < nearest_dz) { nearest_dz = dz; nearest = s; }
        }
    }
    if (weight < 1e-4) { return nearest; }
    return acc / weight;
}
"#;
