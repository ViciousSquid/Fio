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
//! Idle frames draw nothing. While nothing has ever moved the one map is
//! drawn whole when the sun or the frame changes. Once a caster has moved
//! (a fan, a door, a crate that was pushed) the map is made as Python makes
//! it: the standing casters are in a map of their own ([`Still`]), and each
//! time something moves that map is copied and only the casters that have
//! moved are drawn over the copy, which is the same depth. So a thing that
//! moves in a big world costs its own triangles, not the world's.
//! `FIO_SUN_WHOLE=1` draws the one map whole every time, to compare.

use super::shadows::{PICTURE_CORNERS, PICTURE_WGSL};
use fio_app::drawn::{Begin as _, Draw as _};
use fio_app::hd::SunFrame;
use fio_app::shadow_maps::{CasterKey, CasterPool, Moved};
use fio_world::fasthash::FastMap;
use std::ops::Range;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// More restless brushes than this (a long sitting in the editor): those the
/// map was made [`IDLE`] times since they last moved are let stand again
/// when the standing map is drawn.
const MANY: usize = 256;
const IDLE: u64 = 600;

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
    /// The brushes that have moved since the map was first drawn, each with
    /// the `version` it last did at: they are in no standing map.
    restless: FastMap<CasterKey, u64>,
    /// The standing casters' map, while anything is restless.
    still: Option<Still>,
    copy_pipe: crate::later::RenderPipeline,
    copy_layout: wgpu::BindGroupLayout,
    /// `FIO_SUN_WHOLE=1`: no standing map, the one map whole every time.
    pub whole: bool,
    /// Triangles of brushes drawn into the map the last time it was made
    /// again, the standing map's among them (tests, `FIO_SHADOW_TELL`).
    pub last_brushes: u64,
}

/// The casters that stand, as the sun sees them: drawn when one of them
/// moves (it is restless from then on) or the frame changes.
struct Still {
    #[allow(dead_code)]
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    /// For the copy: the map as a texture.
    bind: wgpu::BindGroup,
    size: u32,
    /// The frame and size it was drawn with; `None`: to be drawn.
    of: Option<([u32; 16], u32)>,
}

/// How the sun's map was made again ([`SunMap::prepare`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    /// Every brush is in it: every model goes over them.
    Whole,
    /// The brushes that stand are in the standing map, which was drawn again
    /// (`standing`) or is as it was: the models that stand go over them
    /// there if it was, and [`SunMap::compose`] makes the map of it.
    Parts { standing: bool },
}

/// What the passes say of their own casters ([`SunMap::prepare`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Others {
    /// One of them moved in the map since it was drawn.
    pub moved: bool,
    /// Some of them have moved before, and are in no standing map.
    pub restless: bool,
    /// Those in the standing map are where it has them.
    pub stand: bool,
}

impl Default for Others {
    fn default() -> Others {
        Others {
            moved: true,
            restless: false,
            stand: true,
        }
    }
}

/// What copies a depth map into another of its size, depth for depth, where
/// the scissor lets it: the pipeline, and the layout of its one group (the
/// map copied from). The lamps' standing maps are copied by it too.
pub(super) fn depth_copy(
    device: &crate::later::Device,
) -> (crate::later::RenderPipeline, wgpu::BindGroupLayout) {
    let copy_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("sun depth copy"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    });
    let copy_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sun depth copy"),
        source: wgpu::ShaderSource::Wgsl(COPY_SHADER.into()),
    });
    let copy_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sun depth copy"),
        bind_group_layouts: &[Some(&copy_layout)],
        immediate_size: 0,
    });
    let copy_pipe = device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
        label: Some("sun depth copy"),
        layout: Some(&copy_pl),
        vertex: crate::later::VertexState {
            module: &copy_module,
            entry_point: Some("sun_copy_vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(crate::later::FragmentState {
            module: &copy_module,
            entry_point: Some("sun_copy_fs"),
            compilation_options: Default::default(),
            targets: &[],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    (copy_pipe, copy_layout)
}

/// `0..end` without `gone` (in order, apart).
fn but(end: u32, gone: &[Range<u32>]) -> Vec<Range<u32>> {
    let mut out = Vec::with_capacity(gone.len() + 1);
    let mut at = 0;
    for g in gone {
        if g.start > at {
            out.push(at..g.start);
        }
        at = at.max(g.end);
    }
    if at < end {
        out.push(at..end);
    }
    out
}

fn sun_whole() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FIO_SUN_WHOLE").is_some())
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
        self.still = None;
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
        let (copy_pipe, copy_layout) = depth_copy(device);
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
            restless: FastMap::default(),
            still: None,
            copy_pipe,
            copy_layout,
            whole: sun_whole(),
            last_brushes: 0,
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

    /// Make the map again when a caster it holds, the sun or its frame
    /// changed (`others`: what the passes say of their casters), from the
    /// pool's `solids` and `pictures` in `bufs`, those in the brush textures'
    /// group `textures`. How it was made, if it was ([`Again`]): the passes'
    /// casters then go over the brushes drawn here.
    pub fn prepare(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        pool: &CasterPool,
        bufs: [&wgpu::Buffer; 2],
        textures: &wgpu::BindGroup,
        others: Others,
    ) -> Option<Again> {
        let (Some(want), Some(frame)) = (self.want, self.frame) else {
            self.drawn = None;
            self.still = None;
            return None;
        };
        if want.size != self.size {
            let (tex, view) = depth_tex(&self.device, want.size);
            (self.tex, self.view, self.size) = (tex, view, want.size);
            self.bind_version += 1;
            self.drawn = None;
        }
        let key = (frame.matrix.map(f32::to_bits), want.size);
        let version = pool.changes.version();
        let holds = |m: &&Moved| {
            let centre = std::array::from_fn(|i| (m.lo[i] + m.hi[i]) * 0.5);
            let half = std::array::from_fn(|i| (m.hi[i] - m.lo[i]) * 0.5);
            reaches(&frame.matrix, centre, half)
        };
        // The brushes that moved in the map since it was drawn, where that
        // is known (the same frame, and the pool has not lost count).
        let seen = self.drawn.as_ref().filter(|d| d.0 == key).map(|d| d.1);
        let moved: Option<Vec<CasterKey>> = seen
            .and_then(|seen| pool.changes.since(seen))
            .map(|moved| moved.iter().filter(holds).map(|m| m.key).collect());
        if moved.as_ref().is_some_and(Vec::is_empty) && !others.moved {
            self.drawn = Some((key, version));
            return None;
        }
        let why = match (&self.drawn, &moved) {
            (None, _) => "new",
            (Some(d), _) if d.0 != key => "another frame",
            (_, Some(m)) if !m.is_empty() => "a brush moved",
            (_, None) => "brushes came or went",
            _ => "a model moved",
        };
        // One that has moved is restless from now on, and in no standing map.
        let mut stands = others.stand && self.still.as_ref().is_some_and(|s| s.of == Some(key));
        match &moved {
            Some(moved) => {
                for k in moved {
                    stands &= self.restless.insert(*k, self.version).is_some();
                }
            }
            None => stands = false,
        }
        let parts = !self.whole
            && self.other.is_none()
            && !self.second
            && (others.restless || !self.restless.is_empty());
        self.drawn = Some((key, version));
        self.version += 1;
        self.queue
            .write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&frame.matrix));
        self.last_brushes = 0;
        let said = |what: &str, n: u64| {
            if super::shadows::tell() {
                eprintln!(
                    "shadow tell: sun map {}: {why}; {what}: {n} triangles of brushes",
                    want.size
                );
            }
        };
        if parts && stands {
            said("the standing map is kept", 0);
            return Some(Again::Parts { standing: false });
        }
        let ends = [
            pool.solids.data.len() as u32,
            pool.pictures.data.len() as u32,
        ];
        // What of each array is drawn: all of it, or all but the restless.
        let mut runs = [vec![0..ends[0]], vec![0..ends[1]]];
        if parts {
            // (Many: one that has not moved for long stands again.)
            let (now, many) = (self.version, self.restless.len() > MANY);
            self.restless
                .retain(|k, at| pool.entries.contains_key(k) && !(many && now - *at > IDLE));
            let keys: Vec<CasterKey> = self.restless.keys().copied().collect();
            runs = [
                but(ends[0], &pool.runs(&keys, false)),
                but(ends[1], &pool.runs(&keys, true)),
            ];
        }
        let still = match parts {
            true => Some(match self.still.take().filter(|s| s.size == want.size) {
                Some(s) => s,
                None => {
                    let (tex, view) = depth_tex(&self.device, want.size);
                    let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("sun depth copy"),
                        layout: &self.copy_layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        }],
                    });
                    Still {
                        tex,
                        view,
                        bind,
                        size: want.size,
                        of: None,
                    }
                }
            }),
            false => None,
        };
        let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
            label: Some("sun shadow"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: still.as_ref().map_or(&self.view, |s| &s.view),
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
        if !runs[0].is_empty() {
            pass.set_vertex_buffer(0, bufs[0].slice(..));
            pass.set_pipeline(&self.brush_pipe);
            for r in &runs[0] {
                self.last_brushes += u64::from(r.end - r.start) / 3;
                pass.draw_list(r.clone(), 0..1);
            }
        }
        if !runs[1].is_empty() {
            pass.set_vertex_buffer(0, bufs[1].slice(..));
            pass.set_pipeline(&self.picture_pipe);
            pass.set_bind_group(1, textures, &[]);
            for r in &runs[1] {
                self.last_brushes += u64::from(r.end - r.start) / 3;
                pass.draw_list(r.clone(), 0..1);
            }
        }
        drop(pass);
        match still {
            Some(mut s) => {
                s.of = Some(key);
                self.still = Some(s);
                said("the standing map drawn again", self.last_brushes);
                Some(Again::Parts { standing: true })
            }
            None => {
                self.still = None;
                said("drawn again", self.last_brushes);
                Some(Again::Whole)
            }
        }
    }

    /// The standing map, for the models that stand to go over its brushes
    /// ([`Again::Parts`] whose `standing` is true).
    pub fn standing(&self) -> Option<&wgpu::TextureView> {
        self.still.as_ref().map(|s| &s.view)
    }

    /// Into a pass that begins the map anew ([`Again::Parts`]): the standing
    /// map, and over it the brushes that have moved, where they are now.
    /// The models that have moved go over that.
    pub fn compose(
        &mut self,
        pass: &mut wgpu::RenderPass<'_>,
        pool: &CasterPool,
        bufs: [&wgpu::Buffer; 2],
        textures: &wgpu::BindGroup,
    ) {
        let Some(still) = &self.still else { return };
        pass.set_pipeline(&self.copy_pipe);
        pass.set_bind_group(0, &still.bind, &[]);
        pass.draw_list(0..3, 0..1);
        pass.set_bind_group(0, &self.bind, &[]);
        let keys: Vec<CasterKey> = self.restless.keys().copied().collect();
        let mut drawn = 0;
        let solids = pool.runs(&keys, false);
        if !solids.is_empty() {
            pass.set_vertex_buffer(0, bufs[0].slice(..));
            pass.set_pipeline(&self.brush_pipe);
            for r in solids {
                drawn += u64::from(r.end - r.start) / 3;
                pass.draw_list(r, 0..1);
            }
        }
        let pictures = pool.runs(&keys, true);
        if !pictures.is_empty() {
            pass.set_vertex_buffer(0, bufs[1].slice(..));
            pass.set_pipeline(&self.picture_pipe);
            pass.set_bind_group(1, textures, &[]);
            for r in pictures {
                drawn += u64::from(r.end - r.start) / 3;
                pass.draw_list(r, 0..1);
            }
        }
        self.last_brushes += drawn;
        if super::shadows::tell() {
            eprintln!("shadow tell: sun map: over the standing map {drawn} triangles of brushes");
        }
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

/// The standing map into the map: each texel as it is.
const COPY_SHADER: &str = r#"
@group(0) @binding(0) var standing: texture_depth_2d;
@vertex fn sun_copy_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.5, 1.0);
}
@fragment fn sun_copy_fs(@builtin(position) p: vec4<f32>) -> @builtin(frag_depth) f32 {
    return textureLoad(standing, vec2<i32>(p.xy), 0);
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
