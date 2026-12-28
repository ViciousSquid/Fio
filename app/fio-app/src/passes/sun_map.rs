//! The sun's shadow map, Advanced's and Classic's own sun's (HD_High `_env_sun_shadows`,
//! `_env_draw_shadow_map`): one orthographic depth map of every caster
//! seen from the sun, read by `fioSunShadow` (`sun_shadow` in gfx.rs, a
//! 5x5 tent in nine compared bilinear taps).
//!
//! The casters are the shadow pass's pool (shadows.rs): brushes are drawn
//! with the faces toward the sun culled (closed solids: a lit face cannot
//! shadow itself), polygon offset (1, 1); the models pass's meshes
//! (`ScenePass::draw_sun_casters`) both sides, pushed back more (2.5, 4),
//! and so are the brushes that throw the shadow of a picture with holes
//! (`Caster::picture`): what is seen through them is no closed solid.
//! Python keeps the standing casters in a map of their own and draws the
//! movers over a copy; here the one map is drawn again when a caster in it,
//! the sun or the frame changes, which is the same depth. Idle frames draw
//! nothing.

use super::shadows::{PICTURE_CORNERS, PICTURE_WGSL};
use fio_app::drawn::{Begin as _, Draw as _};
use fio_app::hd::SunFrame;
use fio_app::shadow_maps::{CasterPool, Moved};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// What the sun's map is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunWant {
    /// Toward the sun.
    pub dir: [f64; 3],
    /// `shadow_size`, held to 512..8192.
    pub size: u32,
}

pub struct SunMap {
    device: wgpu::Device,
    queue: crate::uploads::Queue,
    want: Option<SunWant>,
    /// Pictures since `want` was last another ([`SUN_PICTURES`]), and whether
    /// the sun has gone on since.
    waited: u32,
    pending: bool,
    tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    size: u32,
    brush_pipe: crate::later::RenderPipeline,
    picture_pipe: crate::later::RenderPipeline,
    /// The models pass's meshes (`ScenePass::draw_sun_casters`).
    pub mesh_pipe: crate::later::RenderPipeline,
    pub bind: wgpu::BindGroup,
    ubuf: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    /// The standing casters' box (whole units), with the scene it is of.
    pub frame_box: Option<([f64; 3], [f64; 3])>,
    pub frame: Option<SunFrame>,
    /// The frame and size the map was drawn with, and the pool's version it
    /// has followed.
    drawn: Option<(([u32; 16], u32), u64)>,
    /// The same of the models' (`ScenePass::sun_casters_key`).
    pub models_seen: Option<u64>,
    /// Bumped when the texture is made again (the light group follows).
    pub bind_version: u64,
    /// Bumped when what the map holds changes (the view key).
    pub version: u64,
    /// In split screen in a world too wide for one map each view has its own:
    /// the one of the view that is not being drawn, and whether that being
    /// drawn is the second's ([`SunMap::for_view`]).
    other: Option<Box<Place>>,
    second: bool,
}

/// What one view's map is: [`SunMap`]'s fields of the same names.
struct Place {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    size: u32,
    bind: wgpu::BindGroup,
    ubuf: wgpu::Buffer,
    frame: Option<SunFrame>,
    drawn: Option<(([u32; 16], u32), u64)>,
    models_seen: Option<u64>,
}

/// The buffer of a map's matrix, and its group.
fn matrix_of(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("sun matrix"),
        size: 64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("sun matrix"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: ubuf.as_entire_binding(),
        }],
    });
    (ubuf, bind)
}

fn depth_tex(device: &wgpu::Device, size: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sun shadow"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    (tex, view)
}

/// What a shader reads where there is no map.
pub fn stand_in(device: &wgpu::Device) -> wgpu::TextureView {
    depth_tex(device, 1).1
}

/// How deep what need not be closed is drawn: both its sides are, pushed
/// back more.
fn open_depth() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: Default::default(),
        bias: wgpu::DepthBiasState {
            constant: 4,
            slope_scale: 2.5,
            clamp: 0.0,
        },
    }
}

/// The light group's entry for the map (binding 13).
pub fn layout_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 13,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// `new`, or `old` while the sun has hardly moved from it, or has moved so
/// soon (`waits`) that it can wait: and whether that is why.
fn held(old: Option<SunWant>, new: Option<SunWant>, waits: bool) -> (Option<SunWant>, bool) {
    let (Some(o), Some(n)) = (old, new) else {
        return (new, false);
    };
    let gone: f64 = (0..3).map(|i| (o.dir[i] - n.dir[i]).powi(2)).sum();
    let within = |degrees: f64| gone.sqrt() < degrees.to_radians() && o.size == n.size;
    match (within(SUN_STEP), waits && within(SUN_LEAP)) {
        (true, _) => (old, false),
        (_, true) => (old, true),
        _ => (new, false),
    }
}

/// Whether a box about `centre` may show in the map drawn with `frame`: it
/// lies over the frame's square, seen from the sun.
pub fn reaches(frame: &[f32; 16], centre: [f32; 3], half: [f32; 3]) -> bool {
    (0..2).all(|r| {
        let at: f32 = (0..3).map(|c| frame[c * 4 + r] * centre[c]).sum::<f32>() + frame[12 + r];
        let far: f32 = (0..3).map(|c| (frame[c * 4 + r] * half[c]).abs()).sum();
        // (A little over, for the rounding; what is no number may.)
        !(at.abs() - far > 1.001)
    })
}

/// How far the sun goes before its map is drawn again, in degrees: a little
/// under the steps a sky cycle has it go (`fio_sim::sky_cycle::SUN_STEP`), so
/// that one whose colours change more often than that has no more maps drawn.
/// (The shadow of a thing 1,000 units away moves by a unit or two: under half
/// a texel of a map over the 1970s office.)
pub const SUN_STEP: f64 = 0.07;
/// How many pictures of a game being played a map lasts at least while the
/// sun moves. The cycle's steps come by the game's time, so that the slower
/// the pictures came, the more of them drew the map again, which made them
/// slower still.
pub const SUN_PICTURES: u32 = 6;
/// A sun this far from where its map was drawn, in degrees, has not gone
/// there but been put there: that does not wait.
pub const SUN_LEAP: f64 = 10.0;

impl SunMap {
    /// The sun that casts from now on, told once a picture. One that has moved
    /// less than [`SUN_STEP`] since its map was drawn keeps that map, and
    /// `playing` one keeps it for [`SUN_PICTURES`].
    pub fn set_want(&mut self, want: Option<SunWant>, playing: bool) {
        self.waited = self.waited.saturating_add(1);
        let now;
        (now, self.pending) = held(self.want, want, playing && self.waited < SUN_PICTURES);
        if now != self.want {
            (self.want, self.waited) = (now, 0);
        }
    }

    /// The sun has gone on, and its map is drawn again in a picture to come.
    pub fn pending(&self) -> bool {
        self.pending
    }

    /// The view drawn next is the first player's, or the `second`'s; `both`
    /// are drawn in this picture.
    pub fn for_view(&mut self, second: bool, both: bool) {
        let wide = |b: ([f64; 3], [f64; 3])| fio_app::hd::sun_follows(b.0, b.1);
        let own = both && self.want.is_some() && self.frame_box.is_some_and(wide);
        if self.second != (second && own) {
            let mut o = self.other.take().unwrap_or_else(|| {
                let (tex, view) = depth_tex(&self.device, 1);
                let (ubuf, bind) = matrix_of(&self.device, &self.layout);
                Box::new(Place {
                    tex,
                    view,
                    size: 1,
                    bind,
                    ubuf,
                    frame: None,
                    drawn: None,
                    models_seen: None,
                })
            });
            std::mem::swap(&mut self.tex, &mut o.tex);
            std::mem::swap(&mut self.view, &mut o.view);
            std::mem::swap(&mut self.size, &mut o.size);
            std::mem::swap(&mut self.bind, &mut o.bind);
            std::mem::swap(&mut self.ubuf, &mut o.ubuf);
            std::mem::swap(&mut self.frame, &mut o.frame);
            std::mem::swap(&mut self.drawn, &mut o.drawn);
            std::mem::swap(&mut self.models_seen, &mut o.models_seen);
            (self.other, self.second) = (Some(o), !self.second);
        }
        if !own {
            self.other = None;
        }
    }

    /// There is one map, not one for each of two views.
    #[cfg(test)]
    pub fn one_alone(&self) -> bool {
        self.other.is_none() && !self.second
    }

    /// Another number for each texture the light group may have to hold.
    pub fn bound(&self) -> u64 {
        self.bind_version * 2 + u64::from(self.second)
    }

    /// No sun casts a shadow: its map's memory is given back.
    pub fn let_go(&mut self) {
        self.other = None;
        if self.size > 1 {
            (self.tex, self.view) = depth_tex(&self.device, 1);
            self.size = 1;
            self.bind_version += 1;
            self.drawn = None;
        }
    }

    pub fn new(
        device: &crate::later::Device,
        queue: &crate::uploads::Queue,
        textures: &wgpu::BindGroupLayout,
    ) -> SunMap {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sun depth"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let of_pictures = [SHADER, PICTURE_WGSL, PICTURE_SHADER].concat();
        let of_pictures = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sun depth pictures"),
            source: wgpu::ShaderSource::Wgsl(of_pictures.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sun depth"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun depth"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |cull: Option<wgpu::Face>, constant: i32, slope_scale: f32| {
            device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("sun depth"),
                layout: Some(&pl),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("sun_vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: 12,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                    })],
                },
                fragment: None,
                primitive: wgpu::PrimitiveState {
                    cull_mode: cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant,
                        slope_scale,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        // Brushes wind counter-clockwise outward (fio_geometry): the faces
        // toward the sun are the front ones.
        let brush_pipe = pipe(Some(wgpu::Face::Front), 1, 1.0);
        // Models need not be closed: both sides, pushed back more.
        let mesh_pipe = device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("sun depth models"),
            layout: Some(&pl),
            vertex: crate::later::VertexState {
                module: &module,
                entry_point: Some("sun_mesh_vs"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<fio_app::model_obj::ModelVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<fio_app::models::ModelInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4],
                    }),
                ],
            },
            fragment: None,
            primitive: Default::default(),
            depth_stencil: Some(open_depth()),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let picture_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun depth pictures"),
            bind_group_layouts: &[Some(&layout), Some(textures)],
            immediate_size: 0,
        });
        let picture_pipe = device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("sun depth pictures"),
            layout: Some(&picture_layout),
            vertex: crate::later::VertexState {
                module: &of_pictures,
                entry_point: Some("sun_picture_vs"),
                compilation_options: Default::default(),
                buffers: &[Some(PICTURE_CORNERS)],
            },
            fragment: Some(crate::later::FragmentState {
                module: &of_pictures,
                entry_point: Some("sun_picture_fs"),
                compilation_options: Default::default(),
                targets: &[],
            }),
            primitive: Default::default(),
            depth_stencil: Some(open_depth()),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let (ubuf, bind) = matrix_of(device, &layout);
        let (tex, view) = depth_tex(device, 1);
        SunMap {
            device: wgpu::Device::clone(device),
            queue: queue.clone(),
            want: None,
            waited: SUN_PICTURES,
            pending: false,
            tex,
            view,
            size: 1,
            brush_pipe,
            picture_pipe,
            mesh_pipe,
            ubuf,
            bind,
            layout,
            frame_box: None,
            frame: None,
            drawn: None,
            models_seen: None,
            bind_version: 0,
            version: 0,
            other: None,
            second: false,
        }
    }

    pub fn want(&self) -> Option<SunWant> {
        self.want
    }

    /// The frame for this sun over the standing casters' box, around
    /// `camera` in a world too wide for one map.
    pub fn update_frame(&mut self, camera: [f64; 3]) {
        let frame = match (self.want, self.frame_box) {
            (Some(w), Some((lo, hi))) => Some(fio_app::hd::sun_frame(
                w.dir,
                lo,
                hi,
                lo.map(|v| v - 64.0),
                hi.map(|v| v + 64.0),
                w.size,
                Some(camera),
            )),
            _ => None,
        };
        if frame != self.frame {
            self.frame = frame;
            self.version += 1;
        }
    }

    /// Draw the map's brushes when a caster it holds, the sun or its frame
    /// changed (`models`: whether a model did), from the pool's `solids` and
    /// `pictures` in `bufs`, those in the brush textures' group `textures`. Whether it was drawn again:
    /// the models' meshes then go over it (`draw_sun_casters`).
    pub fn prepare(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        pool: &CasterPool,
        bufs: [&wgpu::Buffer; 2],
        textures: &wgpu::BindGroup,
        models: bool,
    ) -> bool {
        let (Some(want), Some(frame)) = (self.want, self.frame) else {
            self.drawn = None;
            return false;
        };
        if want.size != self.size {
            let (tex, view) = depth_tex(&self.device, want.size);
            (self.tex, self.view, self.size) = (tex, view, want.size);
            self.bind_version += 1;
            self.drawn = None;
        }
        let key = (frame.matrix.map(f32::to_bits), want.size);
        let version = pool.changes.version();
        if let Some((_, seen)) = self.drawn.as_mut().filter(|d| d.0 == key && !models) {
            let holds = |m: &Moved| {
                let centre = std::array::from_fn(|i| (m.lo[i] + m.hi[i]) * 0.5);
                let half = std::array::from_fn(|i| (m.hi[i] - m.lo[i]) * 0.5);
                reaches(&frame.matrix, centre, half)
            };
            if pool
                .changes
                .since(*seen)
                .is_some_and(|moved| !moved.iter().any(holds))
            {
                *seen = version;
                return false;
            }
        }
        self.drawn = Some((key, version));
        self.version += 1;
        self.queue
            .write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&frame.matrix));
        let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
            label: Some("sun shadow"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.bind, &[]);
        // (Every caster; the spans none has are triangles of no size.)
        if !pool.solids.data.is_empty() {
            pass.set_vertex_buffer(0, bufs[0].slice(..));
            pass.set_pipeline(&self.brush_pipe);
            pass.draw_list(0..pool.solids.data.len() as u32, 0..1);
        }
        if !pool.pictures.data.is_empty() {
            pass.set_vertex_buffer(0, bufs[1].slice(..));
            pass.set_pipeline(&self.picture_pipe);
            pass.set_bind_group(1, textures, &[]);
            pass.draw_list(0..pool.pictures.data.len() as u32, 0..1);
        }
        true
    }

    /// The shader's rows from `sun_dir` on: toward the sun, its radiance,
    /// the map's matrix and `uSunShadowParams` (1 / size, size, the normal
    /// offset of 1.6 texels, the strength).
    pub fn rows(&self, sun: Option<fio_app::hd::Sun>, strength: f64) -> [f32; 28] {
        let mut out = [0.0f32; 28];
        let Some(sun) = sun else { return out };
        for i in 0..3 {
            out[i] = sun.dir[i] as f32;
            out[4 + i] = sun.rgb[i] as f32;
        }
        // The map is drawn this frame (`prepare`) whenever there is a frame.
        if let (Some(w), Some(f)) = (self.want, self.frame) {
            let size = w.size as f32;
            out[8..24].copy_from_slice(&f.matrix);
            out[24..28].copy_from_slice(&[
                1.0 / size,
                size,
                (f.texel * 1.6) as f32,
                strength as f32,
            ]);
        }
        out
    }
}

const SHADER: &str = r#"
@group(0) @binding(0) var<uniform> m: mat4x4<f32>;
@vertex fn sun_vs(@location(0) p: vec3<f32>) -> @builtin(position) vec4<f32> {
    return m * vec4<f32>(p, 1.0);
}
@vertex fn sun_mesh_vs(@location(0) p: vec3<f32>, @location(4) m0: vec4<f32>, @location(5) m1: vec4<f32>,
                       @location(6) m2: vec4<f32>, @location(7) m3: vec4<f32>) -> @builtin(position) vec4<f32> {
    return m * (mat4x4<f32>(m0, m1, m2, m3) * vec4<f32>(p, 1.0));
}
"#;

const PICTURE_SHADER: &str = r#"
@vertex fn sun_picture_vs(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) tex: u32) -> Picture {
    return Picture(m * vec4<f32>(p, 1.0), p, uv, tex_slot(tex));
}
@fragment fn sun_picture_fs(i: Picture) {
    if (is_hole(i.uv, i.tex_id)) { discard; }
}
"#;
