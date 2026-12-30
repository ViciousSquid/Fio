//! The shadow pass: point-light shadow maps, drawn offscreen before the
//! view (`prepare`), for both renderers. Python's are depth cube-maps
//! (`renderer/forward/lighting.py::render_shadow_maps`, the `depth_cube`
//! programs) and, in HD_High, one depth array of six layers a light
//! (`hd_high/lighting.py`); here, as HD_High: one `Depth32Float` array,
//! layer `slot * 6 + face`, each map in the corner of its layers at its own
//! size. Each texel holds the distance to the light over its reach
//! (`depth_cube.frag`).
//!
//! What gets drawn when (the lights, slots, casters and faces) is
//! `fio_app::shadow_maps`; this file owns the GPU side. The lit shaders
//! read the maps through the light group (group 2, bindings 2..4:
//! [`layout_entries`]): Classic's `calcPointShadow` (twenty nearest taps
//! of the cube, `SHADOW_GLSL`) and Advanced's `POINT_SHADOW_GLSL` (nine
//! hardware-compared bilinear taps), both in `gfx.rs`.
//!
//! The brushes that throw the shadow of a picture with holes
//! (`Caster::picture`) are drawn after the solid ones, by a pipeline of
//! their own ([`PICTURE_WGSL`]); where there are none, nothing is.
//!
//! The renderer (`gfx.rs`) holds this pass itself rather than in
//! `passes::all`: the world's surfaces read what it makes, so the light
//! group is rebuilt when its array is ([`Shadows::bind_version`]).

use super::{LampCaster, ScenePass, Stage, Sync, View};
use fio_app::drawn::{Begin as _, Draw as _};
use fio_app::graphics::{Graphics, Knob};
use fio_app::shadow_maps::{
    self as sm, CasterKey, CasterPool, Drawn, Picked, PictureCorner, ShadowLight, SlotOwners,
    Spans, SHADOW_SLOTS,
};
use fio_world::fasthash::FastSet;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// One cube face's uniform (matrix, light), at the dynamic offset alignment.
const FACE_STRIDE: u64 = 256;
/// The shader's light count (`gfx::MAX_LIGHTS`): the slot of each.
const PACKED: usize = 512;
/// `Shadow` in the shader: 128 `vec4<i32>` of slots, 9 `vec4<f32>` of faces,
/// 9 of where their maps were drawn from, one `vec4<f32>` of how the edges are read.
const BLOCK_BYTES: usize = PACKED * 4 + SHADOW_SLOTS * 32 + 16;
/// Where the last is.
const EDGES_AT: usize = BLOCK_BYTES - 16;

/// `FIO_SHADOW_TAPS=all`: Classic's soft edge reads all twenty of its taps at
/// every pixel, as it did, to hold a picture or a frame's time against (1.0;
/// else 0.0: the last twelve are read only where the first eight do not agree).
fn every_tap() -> f32 {
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let all = ALL.get_or_init(|| std::env::var("FIO_SHADOW_TAPS").is_ok_and(|v| v.trim() == "all"));
    f32::from(u8::from(*all))
}

/// `FIO_SHADOW_UNLIT=1`: a lamp's shadow is looked up even where the lamp
/// sends no light (beside a spot's cone), as it was, to hold a frame's time
/// against (1.0; else 0.0: it is not, and the picture is the same).
fn unlit_too() -> f32 {
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let all = ALL.get_or_init(|| std::env::var("FIO_SHADOW_UNLIT").is_ok_and(|v| v.trim() == "1"));
    f32::from(u8::from(*all))
}

pub struct Shadows {
    device: wgpu::Device,
    queue: crate::uploads::Queue,
    /// `[Renderer] shadows_enabled` and `shadow_map_size`.
    enabled: bool,
    default_size: u32,
    /// The most a lamp's own map size may be, and how soft its shadow's edge
    /// is read (`Knob::ShadowLimit`, `Knob::ShadowEdges`).
    size_limit: u32,
    edges: f32,
    /// The brushes' casters, and the buffers of those that are solid and
    /// those that throw a picture's shadow.
    pub pool: CasterPool,
    pool_buf: wgpu::Buffer,
    picture_buf: wgpu::Buffer,
    /// What the pool and the lights were last taken at.
    scene_seen: Option<u64>,
    lights_seen: Option<u64>,
    /// The thing slots of the Effects' lights when `lights` was made.
    fx_seen: Vec<usize>,
    /// The lit lights that cast shadows, in the light list's order.
    lights: Vec<ShadowLight>,
    lights_version: u64,
    /// The lamps that stand in for the sun: their places in the packed list,
    /// whether or not they cast shadows. A view with a sun of its own has
    /// neither their light nor their maps ([`View::own_sun`]).
    stand_ins: Vec<usize>,
    picked: Picked,
    #[cfg(debug_assertions)]
    checks: fio_app::light_table::Checks,
    /// The view key's part: moves when what the maps hold may have.
    version: u64,
    owners: SlotOwners,
    /// What each slot's map holds, and the pool's version it has followed.
    drawn: [Option<(Drawn, u64)>; SHADOW_SLOTS],
    /// The same of the models ([`Shapes`]).
    shapes: [Shapes; SHADOW_SLOTS],
    /// What of each slot's map is still to be drawn again ([`Stale`]).
    stale: [Stale; SHADOW_SLOTS],
    /// The standing map of each slot that holds something restless
    /// ([`Still`]), and the brushes that are in it.
    still: [Option<Still>; SHADOW_SLOTS],
    standing: [FastSet<CasterKey>; SHADOW_SLOTS],
    /// The brushes that have moved in a lamp's reach: in no standing map.
    restless: FastSet<CasterKey>,
    copy_pipeline: crate::later::RenderPipeline,
    copy_layout: wgpu::BindGroupLayout,
    /// Lamps have standing maps (`FIO_SHADOW_SPLIT=0`: none, as before).
    pub split: bool,
    /// What [`Shadows::draw_maps`] last drew into the lamps' maps: triangles
    /// of brushes, and models.
    pub drawn_last: (u64, usize),
    /// How much smaller than it asks a lamp's map is, by its key, for how
    /// far off the lamp's light ends ([`smaller`]).
    smaller: fio_world::fasthash::FastMap<u32, u8>,
    /// The lamps that follow the sun, by key: where each stood when the map
    /// it shows was drawn, and the picture its last was begun in.
    held: fio_world::fasthash::FastMap<u32, (ShadowLight, u64)>,
    /// The one whose next map is being drawn, a few faces a picture, in a
    /// slot of its own ([`MAKING`]): it is shown when it is whole.
    making: Option<ShadowLight>,
    /// The pictures, counted; how many faces of `making` this one drew.
    picture: u64,
    made: usize,
    /// A game is being played (else no lamp waits).
    playing: bool,
    /// Some lamp stands elsewhere than its map was drawn from.
    turning: bool,
    array: wgpu::Texture,
    array_size: u32,
    array_slots: u32,
    layers: Vec<wgpu::TextureView>,
    sample_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    block_buf: wgpu::Buffer,
    block: Vec<u8>,
    pipeline: crate::later::RenderPipeline,
    picture_pipeline: crate::later::RenderPipeline,
    mesh_pipeline: crate::later::RenderPipeline,
    /// Puts a part of a face back to nothing ([`Part::rect`]).
    wipe_pipeline: crate::later::RenderPipeline,
    face_buf: wgpu::Buffer,
    face_bind: wgpu::BindGroup,
    args_buf: wgpu::Buffer,
    /// The eye of the 3D view being made ready (set by the renderer).
    pub eye: [f64; 3],
    /// What of each slot's map its lamp's cone falls on, for the lamp and
    /// the size it was worked out for (`ShadowLight::lit_rects`).
    lit: [Option<(ShadowLight, u32, Option<[Option<Rect>; 6]>)>; SHADOW_SLOTS],
    /// Where the player stands to what each portal of this picture shows
    /// (`portal_views::plan`), set with `eye`.
    pub through: Vec<[f64; 3]>,
    /// What the player's view shows, and its matrix: the lamps that reach
    /// into it go before all others where there are more than may cast.
    pub frame: Option<(fio_app::in_view::Seen, [f32; 16])>,
    /// Bumped when the array is made again: the light group must be too.
    pub bind_version: u64,
    /// Faces drawn by the last `prepare` (Debug, tests).
    pub faces_drawn_last: usize,
    /// Advanced's sun map (sun_map.rs), drawn from the same pool.
    pub sun: Option<super::sun_map::SunMap>,
    /// ... and what is bound in its place while there is none.
    no_sun: wgpu::TextureView,
    /// The casters' version the sun's framing box is of.
    sun_box_seen: Option<u64>,
    /// How many lights have a map at once, and the widest a map may be, on
    /// this card.
    most: usize,
    widest: u32,
    /// What the passes say of their casters in the sun's map (set by the
    /// renderer), and how the last `prepare` made it again, if it did.
    pub sun_others: super::sun_map::Others,
    pub sun_redrawn: Option<super::sun_map::Again>,
}

/// The light group's shadow bindings (2: the slots and faces, 3: the
/// maps, 4: their comparison sampler).
pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
    let f = wgpu::ShaderStages::FRAGMENT;
    [
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: f,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: f,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: f,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            count: None,
        },
    ]
}

/// The most memory the lamps' maps may take. Every slot is as wide as the
/// widest lamp asks for, so that one of 4096 makes each of its neighbours
/// 400 MB; many drivers make no texture over 2 GB.
const MOST: u64 = 2 << 30;

/// The width of `slots` maps where `size` is asked for: the same, or by
/// quarters less until they fit in [`MOST`]. Shadows get softer, never fewer.
fn fitting(size: u32, slots: u32) -> u32 {
    let bytes = |s: u32| u64::from(s) * u64::from(s) * 4 * 6 * u64::from(slots);
    let mut s = size;
    while bytes(s) > MOST && s > 256 {
        s = s / 4 * 3;
    }
    s
}

fn depth_array(
    device: &wgpu::Device,
    size: u32,
    slots: u32,
) -> (wgpu::Texture, Vec<wgpu::TextureView>, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("shadow maps"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: slots * 6,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let layers = (0..slots * 6)
        .map(|l| {
            tex.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: l,
                array_layer_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    let sample = tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        aspect: wgpu::TextureAspect::DepthOnly,
        ..Default::default()
    });
    (tex, layers, sample)
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Shadows {
    pub fn new(
        device: &crate::later::Device,
        queue: &crate::uploads::Queue,
        card: fio_app::card::Fits,
        textures: &wgpu::BindGroupLayout,
    ) -> Shadows {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("depth_cube"),
            source: wgpu::ShaderSource::Wgsl(DEPTH_SHADER.into()),
        });
        let of_pictures = [DEPTH_SHADER, PICTURE_WGSL, DEPTH_PICTURE_SHADER].concat();
        let of_pictures = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("depth_cube pictures"),
            source: wgpu::ShaderSource::Wgsl(of_pictures.into()),
        });
        let face_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow face"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(96),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("depth_cube"),
            bind_group_layouts: &[Some(&face_layout)],
            immediate_size: 0,
        });
        let picture_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("depth_cube pictures"),
            bind_group_layouts: &[Some(&face_layout), Some(textures)],
            immediate_size: 0,
        });
        let pipe = |vs: &str, buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            let (module, layout, fs) = match vs {
                "depth_picture_vs" => (&of_pictures, &picture_layout, "depth_picture_fs"),
                _ => (&module, &layout, "depth_fs"),
            };
            device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("depth_cube"),
                layout: Some(layout),
                vertex: crate::later::VertexState {
                    module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(crate::later::FragmentState {
                    module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                // Both sides, as Python draws them (GL_CULL_FACE off).
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = pipe(
            "depth_vs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3],
            })],
        );
        let picture_pipeline = pipe("depth_picture_vs", &[Some(PICTURE_CORNERS)]);
        let mesh_pipeline = pipe(
            "depth_mesh_vs",
            &[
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
        );
        let wipe_pipeline =
            device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("depth_cube wipe"),
                layout: Some(&layout),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("depth_wipe_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some("depth_wipe_fs"),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                primitive: wgpu::PrimitiveState::default(),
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
        let (copy_pipeline, copy_layout) = super::sun_map::depth_copy(device);
        let face_buf = buffer(
            device,
            "shadow faces",
            FACE_STRIDE * (SHADOW_SLOTS as u64) * 6,
            wgpu::BufferUsages::UNIFORM,
        );
        let face_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow faces"),
            layout: &face_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &face_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(96),
                }),
            }],
        });
        // A 1x1 placeholder until a light takes a slot (always complete).
        let (array, layers, sample_view) = depth_array(device, 1, 1);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow compare"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let block_buf = buffer(
            device,
            "shadow block",
            BLOCK_BYTES as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        let block = initial_block();
        queue.write_buffer(&block_buf, 0, &block);
        // Fewer layers than eight lamps' maps take: the nearest have them.
        let most = card.shadows as usize;
        let mut picked = sm::Picked::default();
        // (Settings' own number from the first: `set_limits` comes only with a
        // change of them.)
        let asked = Graphics::default().get(Knob::ShadowLamps);
        picked.set_budget(most.min(asked as usize));
        Shadows {
            device: wgpu::Device::clone(device),
            queue: queue.clone(),
            enabled: true,
            default_size: sm::SHADOW_MAP_SIZE,
            size_limit: sm::SHADOW_MAP_SIZE_MAX as u32,
            edges: 2.0,
            pool: Default::default(),
            pool_buf: buffer(device, "shadow casters", 16, wgpu::BufferUsages::VERTEX),
            picture_buf: buffer(device, "shadow pictures", 16, wgpu::BufferUsages::VERTEX),
            scene_seen: None,
            lights_seen: None,
            fx_seen: Vec::new(),
            lights: Vec::new(),
            lights_version: 0,
            stand_ins: Vec::new(),
            picked: Picked::default(),
            #[cfg(debug_assertions)]
            checks: Default::default(),
            version: 0,
            owners: SlotOwners::default(),
            drawn: Default::default(),
            shapes: Default::default(),
            stale: Default::default(),
            still: Default::default(),
            standing: Default::default(),
            restless: FastSet::default(),
            copy_pipeline,
            copy_layout,
            split: split_maps(),
            drawn_last: (0, 0),
            smaller: Default::default(),
            held: Default::default(),
            making: None,
            picture: 0,
            made: 0,
            playing: false,
            turning: false,
            array,
            array_size: 1,
            array_slots: 1,
            layers,
            sample_view,
            sampler,
            block_buf,
            block,
            pipeline,
            picture_pipeline,
            mesh_pipeline,
            wipe_pipeline,
            face_buf,
            face_bind,
            args_buf: buffer(device, "shadow draws", 256, wgpu::BufferUsages::INDIRECT),
            bind_version: 0,
            eye: [0.0; 3],
            through: Vec::new(),
            frame: None,
            lit: [None; SHADOW_SLOTS],
            faces_drawn_last: 0,
            sun: None,
            no_sun: super::sun_map::stand_in(device),
            most,
            widest: device.limits().max_texture_dimension_2d,
            sun_box_seen: None,
            sun_others: Default::default(),
            sun_redrawn: None,
        }
    }

    /// The light group's entries for [`layout_entries`].
    pub fn bind_entries(&self) -> [wgpu::BindGroupEntry<'_>; 3] {
        [
            wgpu::BindGroupEntry {
                binding: 2,
                resource: self.block_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&self.sample_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            },
        ]
    }

    /// `[Renderer] shadows_enabled` and `shadow_map_size` (already clamped).
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn default_size(&self) -> u32 {
        self.default_size
    }

    pub fn set_settings(&mut self, enabled: bool, size: u32) {
        if (enabled, size) != (self.enabled, self.default_size) {
            self.enabled = enabled;
            self.default_size = size;
            self.version += 1;
            self.let_go();
        }
    }

    /// Settings > Advanced > Shadow quality: the largest map a lamp may ask for, how
    /// many lamps have one, and how their edges are read.
    pub fn set_limits(&mut self, size: u32, lamps: usize, edges: f32) {
        (self.size_limit, self.edges) = (size, edges);
        self.picked.set_budget(lamps.min(self.most));
        self.version += 1;
        self.let_go();
    }

    /// The maps made anew, at the size that is now asked for, when next
    /// drawn (the array only grows by itself); none while shadows are off.
    fn let_go(&mut self) {
        (self.array, self.layers, self.sample_view) = depth_array(&self.device, 1, 1);
        (self.array_size, self.array_slots) = (1, 1);
        self.drawn = Default::default();
        self.still = Default::default();
        self.bind_version += 1;
        if !self.enabled {
            if let Some(sun) = &mut self.sun {
                sun.set_want(None, false);
                sun.let_go();
            }
        }
    }

    /// The sun's map as the shaders see it.
    pub fn sun_view(&self) -> &wgpu::TextureView {
        self.sun.as_ref().map_or(&self.no_sun, |s| &s.view)
    }

    /// [`SunMap::compose`](super::sun_map::SunMap::compose) with the pool's
    /// brushes: `textures` is the brush textures' group.
    pub fn sun_compose(&mut self, pass: &mut wgpu::RenderPass<'_>, textures: &wgpu::BindGroup) {
        if let Some(sun) = self.sun.as_mut() {
            let bufs = [&self.pool_buf, &self.picture_buf];
            sun.compose(pass, &self.pool, bufs, textures);
        }
    }

    /// The sun's map made, or let go.
    pub fn sun_map(&mut self, sun: Option<super::sun_map::SunMap>) {
        self.sun = sun;
        self.sun_box_seen = None;
        self.sun_redrawn = None;
        self.sun_others = Default::default();
    }

    /// Advanced's sun (`_env_sun_shadows`): its map while shadows are on
    /// and the sun has a strength (framed per view: `SunMap::update_frame`).
    pub fn set_sun(&mut self, want: Option<super::sun_map::SunWant>, playing: bool) {
        self.playing = playing;
        let Some(sun) = &mut self.sun else { return };
        let want = want
            .filter(|_| self.enabled)
            .map(|w| super::sun_map::SunWant {
                size: w.size.clamp(512, 8192).min(self.widest),
                ..w
            });
        sun.set_want(want, playing);
        if let Some(sun) = self.sun.as_mut().filter(|s| s.want().is_none()) {
            sun.let_go();
        }
    }

    /// How many lamps have a map now.
    #[cfg(test)]
    pub fn with_maps(&self) -> usize {
        self.owners.owner.iter().flatten().count()
    }

    /// The sun, or a lamp that follows it, has gone on, and its map is drawn
    /// again in a picture to come.
    pub fn pending(&self) -> bool {
        self.turning || self.sun.as_ref().is_some_and(|s| s.pending())
    }

    /// The lamps of `picked` that follow the sun put back to where their maps
    /// were drawn from, while those will do; and the one that has waited
    /// longest chosen to have its next drawn, once
    /// [`super::sun_map::SUN_PICTURES`] have been since its last: beside the
    /// one it has where there is `room`, else in its place. A `probe`'s
    /// picture begins none.
    fn hold(
        &mut self,
        picked: &mut [ShadowLight],
        room: impl Fn(&ShadowLight) -> bool,
        probe: bool,
    ) {
        let lights = &self.lights;
        self.held
            .retain(|k, _| lights.iter().any(|l| l.key == *k && l.follows));
        let mut waits: Option<(u64, ShadowLight)> = None;
        for l in picked.iter_mut().filter(|l| l.follows) {
            let slot = self.owners.owner.iter().position(|o| *o == Some(l.key));
            let drawn = slot.is_some_and(|s| self.drawn[s].is_some());
            let old = self.held.get(&l.key).copied();
            match old.filter(|(old, _)| self.playing && drawn && hardly_moved(old, l)) {
                Some((old, begun)) => {
                    let moved = (old.pos, old.cone) != (l.pos, l.cone);
                    if moved && waits.is_none_or(|(b, _)| begun < b) {
                        waits = Some((begun, *l));
                    }
                    (l.pos, l.cone) = (old.pos, old.cone);
                }
                None => {
                    self.held.insert(l.key, (*l, self.picture));
                    self.making = self.making.filter(|m| m.key != l.key);
                }
            }
        }
        let there = |m: &ShadowLight| picked.iter().any(|l| l.key == m.key && l.follows);
        self.making = self.making.filter(there);
        let Some((begun, next)) = waits.filter(|_| self.making.is_none() && !probe) else {
            return;
        };
        if self.picture.saturating_sub(begun) < u64::from(super::sun_map::SUN_PICTURES) {
            return;
        }
        if room(&next) {
            self.held.entry(next.key).and_modify(|h| h.1 = self.picture);
            self.making = Some(ShadowLight {
                packed: None,
                ..next
            });
        } else {
            self.held.insert(next.key, (next, self.picture));
            let l = picked.iter_mut().find(|l| l.key == next.key);
            *l.expect("picked") = next;
        }
    }

    /// Write the block when it differs from what the buffer holds.
    fn send_block(&mut self, block: Vec<u8>) {
        if block != self.block {
            self.queue.write_buffer(&self.block_buf, 0, &block);
            self.block = block;
        }
    }

    /// `_ensure_shadow_array`: room for `size` maps in `slots` slots; the
    /// array only grows. Whether it was made again (every map is gone).
    fn ensure_array(&mut self, size: u32, slots: u32) -> bool {
        if size <= self.array_size && slots <= self.array_slots {
            return false;
        }
        let slots = slots.max(self.array_slots);
        let size = fitting(size.max(self.array_size), slots);
        if (size, slots) == (self.array_size, self.array_slots) {
            return false;
        }
        let (array, layers, sample_view) = depth_array(&self.device, size, slots);
        (self.array, self.layers, self.sample_view) = (array, layers, sample_view);
        (self.array_size, self.array_slots) = (size, slots);
        self.bind_version += 1;
        true
    }

    /// How many shadows show in the view prepared last: one for each light
    /// that has a map and whose packed row `lit` says is in view, and each
    /// caster in its reach. The sun shines on all there is: one for each
    /// object that its map is given, brushes and `sun_models`, where the view
    /// shows the sun's shadows at all.
    pub fn shown(&self, lit: impl Fn(usize) -> bool, sun_models: Option<usize>) -> u32 {
        if !self.enabled {
            return 0;
        }
        let mut n = 0;
        if !self.lights.is_empty() {
            for l in &self.picked.lights {
                let slot = self.owners.owner.iter().position(|o| *o == Some(l.key));
                if let (true, Some(s)) = (l.packed.is_some_and(&lit), slot) {
                    n += self.drawn[s].as_ref().map_or(0, |(d, _)| d.shadows);
                    n += self.shapes[s].held.len() as u32;
                }
            }
        }
        let sun = self.sun.as_ref();
        if let (Some(models), Some(_), Some(_)) = (
            sun_models,
            sun.and_then(|s| s.want()),
            sun.and_then(|s| s.frame),
        ) {
            n += (self.pool.entries.len() + models) as u32;
        }
        n
    }

    fn upload_pool(&mut self) -> usize {
        let (d, q) = (&self.device, &self.queue);
        let CasterPool {
            solids, pictures, ..
        } = &mut self.pool;
        upload(d, q, "shadow casters", solids, &mut self.pool_buf)
            + upload(d, q, "shadow pictures", pictures, &mut self.picture_buf)
    }
}

/// Bring `buf` up to date with `spans`: the bytes written.
fn upload<V: bytemuck::Pod + Default>(
    device: &wgpu::Device,
    queue: &crate::uploads::Queue,
    label: &str,
    spans: &mut Spans<V>,
    buf: &mut wgpu::Buffer,
) -> usize {
    let need = std::mem::size_of_val(&spans.data[..]) as u64;
    if need > buf.size() {
        *buf = buffer(
            device,
            label,
            need.next_power_of_two(),
            wgpu::BufferUsages::VERTEX,
        );
        spans.upload_all();
    }
    let uploads = spans.take_uploads();
    let data: &[u8] = bytemuck::cast_slice(&spans.data);
    match uploads {
        None => 0,
        Some(r) if r.is_empty() => {
            if !data.is_empty() {
                queue.write_buffer(buf, 0, data);
            }
            data.len()
        }
        Some(ranges) => crate::uploads::write_ranges(queue, buf, &spans.data, &ranges),
    }
}

/// Every light without a slot (-1), every face 1 texel wide.
fn initial_block() -> Vec<u8> {
    let mut b = Vec::with_capacity(BLOCK_BYTES);
    for _ in 0..PACKED {
        b.extend_from_slice(&(-1i32).to_le_bytes());
    }
    for v in [[1.0f32, 1.0, 0.0, 0.0], [0.0; 4]] {
        (0..SHADOW_SLOTS).for_each(|_| b.extend_from_slice(bytemuck::bytes_of(&v)));
    }
    for v in [2.0f32, 0.0, 0.0, 0.0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

/// The models a slot's map holds.
#[derive(Default)]
struct Shapes {
    /// The model pass's version they were followed to; none for a map that
    /// is new.
    seen: Option<u64>,
    /// In the order of [`LampCaster::shape`].
    held: Vec<LampCaster>,
}

impl Shapes {
    /// Hold what is in the reach of `l` now. Returns the bounds of what
    /// came, went, moved or turned: where it was and where it is; and the
    /// same of those that stand alone, for a standing map ([`Still`]).
    fn follow(
        &mut self,
        passes: &[Box<dyn ScenePass>],
        l: &ShadowLight,
        texel: f32,
        size: u32,
    ) -> [Vec<Bounds>; 2] {
        let key = passes.iter().map(|p| p.lamp_casters_key()).sum();
        if let Some(seen) = self.seen.replace(key) {
            let moved = |p: &Box<dyn ScenePass>| p.lamp_casters_moved(seen, l.pos, l.far());
            if seen == key || !passes.iter().any(moved) {
                return Default::default();
            }
        }
        let mut now = casters_of(passes, l, texel, size);
        now.sort_unstable();
        let was = std::mem::replace(&mut self.held, now);
        // What is in one and not in the other, of all or of those that stand.
        let apart = |standing: bool| {
            let of = |c: &&LampCaster| !(standing && c.restless);
            let mut a = was.iter().filter(of).peekable();
            let mut b = self.held.iter().filter(of).peekable();
            let mut boxes = Vec::new();
            loop {
                let of = |c: Option<&&LampCaster>| c.map(|c| c.shape());
                match (of(a.peek()), of(b.peek())) {
                    (None, None) => break,
                    (x, y) if x == y => {
                        (a.next(), b.next());
                    }
                    (Some(x), y) if y.is_none_or(|y| x < y) => {
                        boxes.extend(a.next().map(LampCaster::bounds));
                    }
                    _ => boxes.extend(b.next().map(LampCaster::bounds)),
                }
            }
            boxes
        };
        [apart(false), apart(true)]
    }

    /// Whether the standing map has this one: it is held, and was not
    /// restless when the maps were last told of the models.
    fn stands(&self, c: &LampCaster) -> bool {
        let at = self.held.binary_search_by(|h| h.shape().cmp(&c.shape()));
        at.is_ok_and(|i| !self.held[i].restless)
    }
}

/// The models in the reach of `l` that its map, `size` wide, holds: of a
/// Spotlight's, those in its cone.
fn casters_of(
    passes: &[Box<dyn ScenePass>],
    l: &ShadowLight,
    texel: f32,
    size: u32,
) -> Vec<LampCaster> {
    let mut out = Vec::new();
    for p in passes {
        p.lamp_casters(l.pos, l.far(), texel, &mut out);
    }
    out.retain(|c| {
        let (lo, hi) = c.bounds();
        l.lights(lo, hi, size)
    });
    out
}

/// `FIO_SHADOW_WHOLE=1` draws a lamp's map as it was drawn before any of
/// this: every face a change reaches, whole, at once, at the size it asks,
/// seen or not. To hold a picture or a frame's time against.
fn whole_maps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FIO_SHADOW_WHOLE").is_ok_and(|v| v.trim() == "1"))
}

/// `FIO_SHADOW_LAMPS=own`: each view of a picture picks the lamps nearest its
/// own camera, as it was, to hold a frame's time against.
fn own_lamps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FIO_SHADOW_LAMPS").is_ok_and(|v| v.trim() == "own"))
}

/// `FIO_SHADOW_TELL=1`: says, for each lamp whose map something touched this
/// frame, what it was and how much of the map is drawn again.
pub(crate) fn tell() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FIO_SHADOW_TELL").is_some())
}

/// `FIO_SHADOW_REDRAW=1`, a measurement: every lamp's map is taken for
/// undrawn at every frame. With `FIO_SHADOW_WHOLE=1` every face of every
/// shadowed lamp is then drawn whole each frame, which is what making a
/// lamp's shadow afresh costs (a bake of it would cost that once).
fn redraw_every_frame() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FIO_SHADOW_REDRAW").is_ok_and(|v| v.trim() == "1"))
}

/// A box in the world: its low and high corner.
type Bounds = ([f32; 3], [f32; 3]);

/// A part of a face, in texels: `[x0, y0, x1, y1]`.
type Rect = [u32; 4];

/// The parts of one face that are drawn apart, at most; more are the face.
const MOST_PARTS: usize = 8;

/// Whole faces drawn again in one go, of maps that have been drawn before:
/// the others wait their turn, a frame or two behind what moved.
const WHOLE_FACES_A_FRAME: usize = 2;

/// Marks the slot of the map being drawn ([`Shadows::making`]): its lamp's
/// key, and this.
const MAKING: u32 = 1 << 31;

/// The widest map a lamp that follows the sun has a second of, to draw while
/// the first is shown (100 MB): a wider one is drawn in one go.
const WIDEST_MADE: u32 = 2048;

/// Whether the map of a lamp drawn when it was `old` will do for a little,
/// now that the sun has taken it to `now`.
fn hardly_moved(old: &ShadowLight, now: &ShadowLight) -> bool {
    let kind = |l: &ShadowLight| (l.radius, l.filter, l.plane, l.cone.map(|c| c.cos));
    let gone: f32 = (0..3).map(|i| (old.pos[i] - now.pos[i]).powi(2)).sum();
    let leap = (super::sun_map::SUN_LEAP as f32).to_radians();
    let turned = match (old.cone, now.cone) {
        (Some(a), Some(b)) => (0..3).map(|i| a.way[i] * b.way[i]).sum::<f32>() < leap.cos(),
        _ => false,
    };
    kind(old) == kind(now) && gone.sqrt() < now.radius * leap && !turned
}

/// What of a slot's map is still to be drawn again, face by face. A caster
/// that came, went or moved has its part of the face wiped and drawn again
/// with what else shows there, and the rest of the face stays as it is: a
/// beacon that turns costs its own triangles, where it cost every model in
/// the lamp's reach. What no eye is near enough to see waits here.
#[derive(Default)]
struct Stale {
    /// Never drawn for the light the slot has now: it cannot wait.
    unmade: [bool; 6],
    /// All of the face.
    whole: [bool; 6],
    /// Else what shows where these are and were.
    boxes: [Vec<Bounds>; 6],
}

impl Stale {
    /// Of a map that is new: every face.
    fn all() -> Stale {
        Stale {
            unmade: [true; 6],
            whole: [true; 6],
            boxes: Default::default(),
        }
    }

    /// These changed.
    fn add(&mut self, boxes: Vec<Bounds>, l: &ShadowLight) {
        let (at, far) = (l.pos.map(f64::from), l.far() as f64);
        for b in boxes {
            let faces = sm::faces_touched(&[b], at, far);
            for face in 0..6 {
                if !faces[face] || self.whole[face] {
                    continue;
                }
                self.boxes[face].push(b);
                if self.boxes[face].len() > 4 * MOST_PARTS || whole_maps() {
                    self.all_of(face);
                }
            }
        }
    }

    fn all_of(&mut self, face: usize) {
        self.whole[face] = true;
        self.boxes[face].clear();
    }

    fn is_stale(&self, face: usize) -> bool {
        self.whole[face] || !self.boxes[face].is_empty()
    }

    /// The parts of `face` to draw for its boxes, joined where they meet;
    /// `None`: all of it (they come to more than half of it, or too many).
    fn parts(&self, face: usize, l: &ShadowLight, size: u32) -> Option<Vec<Rect>> {
        if self.whole[face] {
            return None;
        }
        let mut rects: Vec<Rect> = Vec::new();
        for b in &self.boxes[face] {
            let Some(mut r) = sm::face_rect(b, l.pos, l.far(), face, size) else {
                continue;
            };
            while let Some(i) = rects.iter().position(|o| meet(o, &r)) {
                let o = rects.swap_remove(i);
                r = [
                    r[0].min(o[0]),
                    r[1].min(o[1]),
                    r[2].max(o[2]),
                    r[3].max(o[3]),
                ];
            }
            rects.push(r);
        }
        let area = |r: &Rect| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1]);
        let all: u64 = rects.iter().map(area).sum();
        (rects.len() <= MOST_PARTS && all * 2 <= u64::from(size) * u64::from(size)).then_some(rects)
    }
}

fn meet(a: &Rect, b: &Rect) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// How many times a lamp's map is halved for how far from the eye its light
/// ends (`out`, in world units; none while the eye is in its reach), given
/// what it was: it changes only a little way past a step, so that an eye
/// that stands at one does not have the map drawn again and again.
fn smaller(out: f64, was: Option<u8>) -> u8 {
    const STEPS: [f64; 2] = [512.0, 1536.0];
    const PAST: f64 = 96.0;
    let now = STEPS.iter().filter(|s| out > **s).count() as u8;
    match was {
        Some(was) if was != now => {
            let step = STEPS[usize::from(was.min(now))];
            match (out - step).abs() > PAST {
                true => now,
                false => was,
            }
        }
        _ => now,
    }
}

/// The widest map that has a standing one beside it (100 MB).
const WIDEST_STILL: u32 = 2048;

/// `FIO_SHADOW_SPLIT=0`: no lamp has a standing map, and a part of a face is
/// drawn again with all that shows there, as before. To compare.
fn split_maps() -> bool {
    !std::env::var("FIO_SHADOW_SPLIT").is_ok_and(|v| v.trim() == "0")
}

/// A slot's standing map: its six faces with all the slot holds but what has
/// moved before (a fan's blades, a door, a bot). Where something moves, that
/// part of the face is copied from here and only the restless are drawn over
/// the copy, which is the same depth as all of them drawn afresh: a fan that
/// turns in a lamp's light costs its blades, where it cost every brush and
/// model behind them. Made a face at a time, when a part of that face is
/// first drawn again.
struct Still {
    #[allow(dead_code)]
    tex: wgpu::Texture,
    layers: Vec<wgpu::TextureView>,
    /// For the copy: each face as a texture.
    binds: Vec<wgpu::BindGroup>,
    /// What of it is to be drawn again (`unmade`: a face never drawn).
    stale: Stale,
}

impl Still {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, size: u32) -> Still {
        let (tex, layers, _) = depth_array(device, size, 1);
        let bind = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow depth copy"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        Still {
            binds: layers.iter().map(bind).collect(),
            tex,
            layers,
            stale: Stale::all(),
        }
    }
}

/// What a part draws, and into which map.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// All that shows there, into the slot's map.
    All,
    /// What stands, into the standing map.
    Standing,
    /// The standing map's copy and the restless over it, into the slot's.
    Over,
}

/// One part of a map to draw this frame.
struct Part {
    kind: Kind,
    face: usize,
    /// The part of the face (wiped first); `None`: all of it, cleared.
    rect: Option<Rect>,
    /// All of the face is cleared first, whatever the part.
    clear: bool,
    /// The brushes' draws in the frame's indirect buffer: first and count,
    /// and their triangles.
    draws: (u32, u32, u64),
    /// The same of those that throw a picture's shadow.
    pictures: (u32, u32, u64),
    /// The models drawn over them, in the order the model pass has them.
    models: Vec<LampCaster>,
}

/// One map to draw this frame.
struct Job {
    slot: usize,
    light: ShadowLight,
    size: u32,
    parts: Vec<Part>,
}

impl Shadows {
    /// `render_shadow_maps`: pick the lights, give them slots, and draw the
    /// faces whose casters changed; then the slots and filters the lit
    /// passes read.
    /// `passes` draw the models that cast ([`ScenePass::draw_lamp_casters`]).
    pub fn draw_maps(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        view: &View<'_>,
        passes: &[Box<dyn ScenePass>],
    ) {
        self.faces_drawn_last = 0;
        self.drawn_last = (0, 0);
        if !self.split {
            self.still = Default::default();
        }
        if tell() {
            eprintln!(
                "shadow tell: frame cam {:?} probe {} eye {:?}",
                view.cam.pos, view.probe, self.eye
            );
        }
        self.sun_redrawn = self.sun.as_mut().and_then(|sun| {
            let bufs = [&self.pool_buf, &self.picture_buf];
            sun.prepare(enc, &self.pool, bufs, view.groups[1], self.sun_others)
        });
        let mut block = initial_block();
        block[EDGES_AT..EDGES_AT + 4].copy_from_slice(&self.edges.to_le_bytes());
        block[EDGES_AT + 4..EDGES_AT + 8].copy_from_slice(&every_tap().to_le_bytes());
        block[EDGES_AT + 8..EDGES_AT + 12].copy_from_slice(&unlit_too().to_le_bytes());
        if view.own_sun {
            for k in &self.stand_ins {
                block[k * 4..k * 4 + 4].copy_from_slice(&(-2i32).to_le_bytes());
            }
        }
        if !self.enabled {
            self.turning = false;
            self.send_block(block);
            return;
        }
        let mut lights = std::borrow::Cow::Borrowed(&self.lights);
        if view.own_sun && lights.iter().any(|l| l.follows) {
            lights.to_mut().retain(|l| !l.follows);
        }
        if lights.is_empty() {
            self.owners.clear();
            self.drawn = Default::default();
            self.still = Default::default();
            (self.making, self.turning) = (None, false);
            self.send_block(block);
            return;
        }
        // One set of lamps for the whole picture, whichever of its views this
        // is: each its own would take the others' maps and have them drawn
        // again, and the others take them back, every frame. The nearest to
        // the player, or to where the player stands to what a portal shows;
        // with fewer lamps than there could be (Settings: two), those in the
        // player's own view first. (A reflection probe's picture is made once
        // and kept: its own.)
        let cam = match view.probe {
            true => view.cam.pos.map(f64::from),
            false => self.eye,
        };
        let mut seen_by = vec![cam];
        if !view.probe && !self.picked.held_back() {
            seen_by.extend(&self.through);
        }
        if own_lamps() && !self.picked.held_back() {
            seen_by = vec![view.cam.pos.map(f64::from)];
        }
        let of = self.lights_version * 2 + u64::from(view.own_sun);
        match &self.frame {
            Some((frame, m)) if !view.probe && self.picked.held_back() => {
                self.picked.update_in(&lights, of, cam, (frame, m));
            }
            _ => self.picked.update_by(&lights, of, &seen_by),
        }
        let mut picked = self.picked.lights.clone();
        let (default_size, limit) = (self.default_size, self.size_limit.min(self.widest));
        // A lamp whose light ends far from the player has a smaller map: by
        // the player's eye, whoever's view this is.
        let eye = self.eye;
        let was = std::mem::take(&mut self.smaller);
        for l in &picked {
            let away = (0..3).map(|k| (eye[k] - f64::from(l.pos[k])).powi(2));
            let out = (away.sum::<f64>().sqrt() - f64::from(l.far())).max(0.0);
            let by = match whole_maps() {
                true => 0,
                false => smaller(out, was.get(&l.key).copied()),
            };
            self.smaller.insert(l.key, by);
        }
        let halved = self.smaller.clone();
        let size_of = |l: &ShadowLight| {
            let [softness, bias, own] = l.filter;
            let size = sm::slot_size([softness, bias, own.min(limit as f32)], default_size);
            let by = halved.get(&l.key).copied().unwrap_or(0);
            (size.min(limit) >> by).max(256.min(size))
        };
        let now = picked.clone();
        // Room for one map more, `size` wide.
        let one_more = now.len() as u32 + 1;
        let most_layers = self.device.limits().max_texture_array_layers;
        let array_size = self.array_size;
        let room = |l: &ShadowLight| {
            let size = size_of(l);
            size <= WIDEST_MADE
                && one_more * 6 <= most_layers
                && fitting(size.max(array_size), one_more) >= size.max(array_size)
        };
        let spare = self.playing && now.iter().any(|l| l.follows && room(l));
        self.hold(&mut picked, room, view.probe);
        let making = self.making;
        let mut keys: Vec<u32> = picked.iter().map(|l| l.key).collect();
        keys.extend(making.map(|m| m.key | MAKING));
        let (slots, fresh) = self.owners.assign(&keys);
        for s in fresh {
            self.drawn[s] = None;
            self.still[s] = None;
        }
        let light_of = |key: u32| match making {
            Some(m) if key & MAKING != 0 => m,
            _ => *picked.iter().find(|l| l.key == key).expect("picked"),
        };
        let size = slots
            .iter()
            .map(|&(k, _)| size_of(&light_of(k)))
            .max()
            .unwrap_or(1);
        let count = slots.iter().map(|&(_, s)| s as u32 + 1).max().unwrap_or(1);
        // (Room for the next map of a sun's lamp from the first, not when it
        // first moves: every map is drawn again when the array is made.)
        let count = count.max(now.len() as u32 + u32::from(spare));
        if self.ensure_array(size, count) || redraw_every_frame() {
            self.drawn = Default::default();
            self.still = Default::default();
        }
        // (No wider than the maps came out: `fitting` makes them smaller where
        // there are many.)
        let widest = self.array_size;
        let size_of = |l: &ShadowLight| size_of(l).min(widest);
        // The maps to draw. A slot whose light and size stand is told what
        // changed, and has those parts of its faces drawn again; one that is
        // new has its casters found afresh and all of it drawn. Of both,
        // only the faces an eye is near enough to see anything by: the
        // others wait ([`Stale`]).
        let mut jobs = Vec::new();
        let mut args: Vec<u32> = Vec::new();
        let version = self.pool.changes.version();
        let eyes = [cam, view.cam.pos.map(f64::from)];
        let reach = f64::from(view.far);
        let mut whole_left = match whole_maps() {
            true => usize::MAX,
            false => WHOLE_FACES_A_FRAME,
        };
        // (Of a map not shown yet, so many a picture, however many views.)
        let mut made_left = whole_left.saturating_sub(self.made);
        let mut made_whole = making.is_some();
        for &(k, s) in &slots {
            let l = light_of(k);
            let unseen = k & MAKING != 0;
            let left = match unseen {
                true => &mut made_left,
                false => &mut whole_left,
            };
            let size = size_of(&l);
            // (A texel's width a unit from the lamp.)
            let texel = match whole_maps() {
                true => 0.0,
                false => 2.0 / size as f32,
            };
            let stale = &mut self.stale[s];
            let (still, standing) = (&mut self.still[s], &mut self.standing[s]);
            let mut moves = false;
            let mut why = String::new();
            if tell()
                && self.drawn[s]
                    .as_ref()
                    .is_some_and(|(d, _)| !d.is_of(&l, size))
            {
                why += " light-or-size-changed";
            }
            match self.drawn[s].as_mut().filter(|(d, _)| d.is_of(&l, size)) {
                Some((d, seen)) => {
                    if *seen != version {
                        match self.pool.changes.since(*seen) {
                            Some(moved) => {
                                // One that moves where it is held is restless
                                // from now on; the standing map has what is
                                // held and is not.
                                let (mut boxes, mut stood) = (Vec::new(), Vec::new());
                                let split = still.is_some();
                                d.follow_each(&self.pool, moved, &l, |key, was, now| {
                                    boxes.extend(was);
                                    boxes.extend(now);
                                    if was.is_some() && now.is_some() {
                                        self.restless.insert(key);
                                    }
                                    if !split {
                                        return;
                                    }
                                    if standing.remove(&key) {
                                        stood.extend(was);
                                    }
                                    if now.is_some() && !self.restless.contains(&key) {
                                        standing.insert(key);
                                        stood.extend(now);
                                    }
                                });
                                if tell() && !boxes.is_empty() {
                                    why += &format!(" brushes-moved({})", moved.len());
                                }
                                moves |= !boxes.is_empty();
                                stale.add(boxes, &l);
                                if let Some(still) = still.as_mut() {
                                    still.stale.add(stood, &l);
                                }
                            }
                            None => {
                                let next = Drawn::now(&self.pool, &l, size);
                                let faces = d.faces_to(&next, &l);
                                (0..6).filter(|&f| faces[f]).for_each(|f| stale.all_of(f));
                                if let Some(still) = still.as_mut() {
                                    let faces = (0..6).filter(|&f| faces[f]);
                                    faces.for_each(|f| still.stale.all_of(f));
                                    let keys = next.casters.iter().map(|c| c.0);
                                    *standing =
                                        keys.filter(|k| !self.restless.contains(k)).collect();
                                }
                                *d = next;
                                why += " brushes-lost-count";
                            }
                        }
                        *seen = version;
                    }
                    let [boxes, stood] = self.shapes[s].follow(passes, &l, texel, size);
                    if tell() && !boxes.is_empty() {
                        why += &format!(" models-moved({})", boxes.len());
                    }
                    moves |= !boxes.is_empty();
                    stale.add(boxes, &l);
                    if let Some(still) = still.as_mut() {
                        still.stale.add(stood, &l);
                    }
                    // Something moved in a map that holds what is restless:
                    // it has a standing map from now on, made face by face.
                    let wide = size <= WIDEST_STILL && !whole_maps();
                    if moves && still.is_none() && self.split && wide && !unseen && !l.follows {
                        let of = |k: &CasterKey| self.restless.contains(k);
                        let holds = d.casters.iter().any(|c| of(&c.0))
                            || self.shapes[s].held.iter().any(|c| c.restless);
                        if holds {
                            *still = Some(Still::new(&self.device, &self.copy_layout, size));
                            let keys = d.casters.iter().map(|c| c.0);
                            *standing = keys.filter(|k| !of(k)).collect();
                        }
                    }
                }
                None => {
                    why += " new";
                    self.drawn[s] = Some((Drawn::now(&self.pool, &l, size), version));
                    self.shapes[s] = Shapes::default();
                    self.shapes[s].follow(passes, &l, texel, size);
                    *stale = Stale::all();
                    *still = None;
                    standing.clear();
                }
            }
            // What is drawn of it now: (face, its part or all of it). Of a
            // Spotlight's map, never more of a face than its cone falls on:
            // the rest is not read by anything.
            let lit = match self.lit[s].filter(|(of, wide, _)| (*of, *wide) == (l, size)) {
                Some((_, _, rects)) => rects,
                None => {
                    let rects = l.lit_rects(size);
                    self.lit[s] = Some((l, size, rects));
                    rects
                }
            };
            let mut due: Vec<(usize, Option<Rect>, bool)> = Vec::new();
            for face in 0..6 {
                if !stale.is_stale(face) {
                    continue;
                }
                let all = match lit.as_ref().map(|r| r[face]) {
                    // (No part of this face is ever read; or a little of it,
                    // once the sun has taken its lamp on.)
                    Some(None) => {
                        if l.follows && stale.unmade[face] {
                            due.push((face, Some([0; 4]), true));
                        }
                        (stale.unmade[face], stale.whole[face]) = (false, false);
                        stale.boxes[face].clear();
                        continue;
                    }
                    Some(Some(r)) if r != [0, 0, size, size] => Some(r),
                    _ => None,
                };
                let near = |e: &[f64; 3]| sm::face_near(l.pos, l.far(), face, *e, reach);
                if !eyes.iter().any(near) && !whole_maps() {
                    continue;
                }
                // (A part's worth of a face does not wait its turn.)
                let area = |r: &Rect| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1]);
                let little = all.is_some_and(|r| area(&r) * 4 <= u64::from(size) * u64::from(size));
                let within = |r: Rect| match all {
                    None => Some(r),
                    Some(a) => {
                        let r = [
                            r[0].max(a[0]),
                            r[1].max(a[1]),
                            r[2].min(a[2]),
                            r[3].min(a[3]),
                        ];
                        (r[0] < r[2] && r[1] < r[3]).then_some(r)
                    }
                };
                match stale.parts(face, &l, size) {
                    Some(rects) => due.extend(
                        rects
                            .into_iter()
                            .filter_map(within)
                            .map(|r| (face, Some(r), false)),
                    ),
                    // (One never drawn would be read as it is.)
                    None if !unseen && (stale.unmade[face] || little) => {
                        due.push((face, all, l.follows && stale.unmade[face]))
                    }
                    None if *left > 0 => {
                        *left -= 1;
                        self.made += usize::from(unseen);
                        due.push((face, all, l.follows && stale.unmade[face]));
                    }
                    None => {
                        stale.all_of(face);
                        made_whole &= !unseen;
                        continue;
                    }
                }
                (stale.unmade[face], stale.whole[face]) = (false, false);
                stale.boxes[face].clear();
            }
            if tell() && !(why.is_empty() && due.is_empty()) {
                let whole = due.iter().filter(|d| d.1.is_none()).count();
                eprintln!(
                    "shadow tell: lamp {} slot {s} size {size} reach {:.0}:{why}; drawn now: {whole} whole faces, {} parts",
                    l.key,
                    l.far(),
                    due.len() - whole
                );
            }
            if due.is_empty() {
                continue;
            }
            // Where the slot has a standing map, each face that is drawn
            // has its own made up to date first (all of one never drawn, if
            // whole faces are left this frame), and is then that map's copy
            // with the restless over it. A face whose standing map must
            // wait is drawn with all that shows there, as before.
            let mut work: Vec<(Kind, usize, Option<Rect>, bool)> = Vec::new();
            let mut ready = [false; 6];
            if let Some(still) = self.still[s].as_mut() {
                let mut asked = [false; 6];
                for &(face, rect, _) in &due {
                    if rect == Some([0; 4]) || std::mem::replace(&mut asked[face], true) {
                        continue;
                    }
                    ready[face] = !still.stale.is_stale(face);
                    if ready[face] {
                        continue;
                    }
                    let all = match lit.as_ref().and_then(|r| r[face]) {
                        Some(r) if r != [0, 0, size, size] => Some(r),
                        _ => None,
                    };
                    let within = |r: Rect| match all {
                        None => Some(r),
                        Some(a) => {
                            let r = [
                                r[0].max(a[0]),
                                r[1].max(a[1]),
                                r[2].min(a[2]),
                                r[3].min(a[3]),
                            ];
                            (r[0] < r[2] && r[1] < r[3]).then_some(r)
                        }
                    };
                    let parts = match still.stale.unmade[face] {
                        true => None,
                        false => still.stale.parts(face, &l, size),
                    };
                    match parts {
                        Some(rects) => {
                            let rects = rects.into_iter().filter_map(within);
                            work.extend(rects.map(|r| (Kind::Standing, face, Some(r), false)));
                        }
                        None if *left > 0 => {
                            *left -= 1;
                            work.push((Kind::Standing, face, all, false));
                        }
                        None => continue,
                    }
                    let stale = &mut still.stale;
                    (stale.unmade[face], stale.whole[face]) = (false, false);
                    stale.boxes[face].clear();
                    ready[face] = true;
                }
            }
            work.extend(due.into_iter().map(|(face, rect, clear)| {
                let kind = match ready[face] && rect != Some([0; 4]) {
                    true => Kind::Over,
                    false => Kind::All,
                };
                (kind, face, rect, clear)
            }));
            let held = &self.drawn[s].as_ref().expect("drawn").0.casters;
            let models = casters_of(passes, &l, texel, size);
            let (at, far) = (l.pos.map(f64::from), l.far() as f64);
            let (standing, shapes) = (&self.standing[s], &self.shapes[s]);
            let mut parts = Vec::with_capacity(work.len());
            for (kind, face, rect, clear) in work {
                // Which of what shows there this part draws.
                let brush = |key: &CasterKey| match kind {
                    Kind::All => true,
                    Kind::Standing => standing.contains(key),
                    Kind::Over => !standing.contains(key),
                };
                let model = |c: &LampCaster| match kind {
                    Kind::All => true,
                    Kind::Standing => shapes.stands(c),
                    Kind::Over => !shapes.stands(c),
                };
                // What shows in the part: all that the slot holds, for a face.
                let shows = |b: &Bounds| match rect {
                    None => true,
                    Some(r) => {
                        sm::faces_touched(&[*b], at, far)[face]
                            && sm::face_rect(b, l.pos, l.far(), face, size)
                                .is_some_and(|c| meet(&c, &r))
                    }
                };
                let keys: Vec<_> = held
                    .iter()
                    .filter(|c| brush(&c.0) && shows(&(c.2, c.3)))
                    .map(|c| c.0)
                    .collect();
                let mut draws = |pictured: bool| {
                    let first = (args.len() / 4) as u32;
                    let mut tris = 0;
                    for r in self.pool.runs(&keys, pictured) {
                        tris += u64::from(r.end - r.start) / 3;
                        args.extend([r.end - r.start, 1, r.start, 0]);
                    }
                    (first, (args.len() / 4) as u32 - first, tris)
                };
                let solids = draws(false);
                let pictures = match self.pool.pictures.data.is_empty() {
                    true => (0, 0, 0),
                    false => draws(true),
                };
                let mut models = models.clone();
                models.retain(|c| {
                    model(c)
                        && sm::faces_touched(&[c.bounds()], at, far)[face]
                        && shows(&c.bounds())
                });
                parts.push(Part {
                    kind,
                    face,
                    rect,
                    clear,
                    draws: solids,
                    pictures,
                    models,
                });
            }
            jobs.push(Job {
                slot: s,
                light: l,
                size,
                parts,
            });
        }
        // The next map of a sun's lamp is whole: it is shown from now on.
        let mut slots = slots;
        if let Some(m) = making.filter(|_| made_whole) {
            let at = |k: u32| slots.iter().position(|(o, _)| *o == k);
            if let (Some(old), Some(new)) = (at(m.key), at(m.key | MAKING)) {
                let (was, is) = (slots[old].1, slots[new].1);
                self.owners.owner[is] = Some(m.key);
                self.owners.owner[was] = None;
                self.drawn[was] = None;
                self.still[was] = None;
                slots[old].1 = is;
                self.held.entry(m.key).and_modify(|h| h.0 = m);
                self.making = None;
            }
        }
        // The lit passes' block: each packed light's slot, each slot's face
        // width, its share of a layer and its filter, and from where the
        // light is to where its map was drawn from.
        let layer = self.array_size as f32;
        self.turning = self.making.is_some();
        for l in &now {
            let Some(&(_, s)) = slots.iter().find(|(k, _)| *k == l.key) else {
                continue;
            };
            if let Some(p) = l.packed {
                block[p * 4..p * 4 + 4].copy_from_slice(&(s as i32).to_le_bytes());
            }
            let w = size_of(l) as f32;
            let at = PACKED * 4 + s * 16;
            let row = [w, w / layer, l.filter[0], l.filter[1]];
            block[at..at + 16].copy_from_slice(bytemuck::bytes_of(&row));
            if let Some((h, _)) = self.held.get(&l.key).filter(|_| l.follows) {
                let [x, y, z] = [0, 1, 2].map(|i| h.pos[i] - l.pos[i]);
                let at = at + SHADOW_SLOTS * 16;
                block[at..at + 16].copy_from_slice(bytemuck::bytes_of(&[x, y, z, 0.0f32]));
                self.turning |= (h.pos, h.cone) != (l.pos, l.cone);
            }
        }
        self.send_block(block);
        if jobs.is_empty() {
            return;
        }
        let all_parts = || jobs.iter().flat_map(|j| j.parts.iter());
        self.drawn_last = (
            all_parts().map(|p| p.draws.2 + p.pictures.2).sum(),
            all_parts().map(|p| p.models.len()).sum(),
        );
        if tell() {
            let parts = || {
                jobs.iter()
                    .flat_map(|j| j.parts.iter().map(move |p| (j.size, p)))
            };
            let (tris, models) = self.drawn_last;
            let of = |kind: Kind| parts().filter(|(_, p)| p.kind == kind).count();
            eprintln!(
                "shadow tell: parts: {} with all that shows, {} of standing maps, {} copies of those",
                of(Kind::All),
                of(Kind::Standing),
                of(Kind::Over)
            );
            let texels: u64 = parts()
                .map(|(size, p)| match p.rect {
                    None => u64::from(size) * u64::from(size),
                    Some(r) => u64::from(r[2] - r[0]) * u64::from(r[3] - r[1]),
                })
                .sum();
            eprintln!(
                "shadow tell: drawn {tris} triangles and {models} models into {texels} texels"
            );
        }
        if !args.is_empty() {
            let need = (args.len() * 4) as u64;
            if need > self.args_buf.size() {
                self.args_buf = buffer(
                    &self.device,
                    "shadow draws",
                    need.next_power_of_two(),
                    wgpu::BufferUsages::INDIRECT,
                );
            }
            self.queue
                .write_buffer(&self.args_buf, 0, bytemuck::cast_slice(&args));
        }
        for job in &jobs {
            // Its six faces in one write (the light's alone: the same for a
            // face not drawn now).
            let far = job.light.far();
            let [x, y, z] = [0, 1, 2].map(|k| job.light.pos[k]);
            let mut rows = vec![0.0f32; (FACE_STRIDE as usize / 4) * 6];
            for (face, row) in rows.chunks_exact_mut(FACE_STRIDE as usize / 4).enumerate() {
                row[..16].copy_from_slice(&sm::face_view_proj(job.light.pos, far, face));
                row[16..20].copy_from_slice(&[x, y, z, far]);
                row[20..24].copy_from_slice(&job.light.plane);
            }
            let at = FACE_STRIDE * (job.slot * 6) as u64;
            self.queue
                .write_buffer(&self.face_buf, at, bytemuck::cast_slice(&rows));
        }
        for job in &jobs {
            let mut last = None;
            for part in &job.parts {
                let face = part.face;
                // (A face counts once, in however many parts.)
                let nothing = part.rect == Some([0; 4]);
                let counts = !nothing && part.kind != Kind::Standing;
                self.faces_drawn_last += usize::from(counts && last.replace(face) != Some(face));
                let still = self.still[job.slot]
                    .as_ref()
                    .filter(|_| part.kind != Kind::All);
                let load = match part.rect.filter(|_| !part.clear) {
                    None => wgpu::LoadOp::Clear(1.0),
                    Some(_) => wgpu::LoadOp::Load,
                };
                let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                    label: Some("shadow face"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: match still.filter(|_| part.kind == Kind::Standing) {
                            Some(still) => &still.layers[face],
                            None => &self.layers[job.slot * 6 + face],
                        },
                        depth_ops: Some(wgpu::Operations {
                            load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                if nothing {
                    continue;
                }
                let group = [(FACE_STRIDE * (job.slot * 6 + face) as u64) as u32];
                pass.set_viewport(0.0, 0.0, job.size as f32, job.size as f32, 0.0, 1.0);
                match part.rect {
                    None => pass.set_scissor_rect(0, 0, job.size, job.size),
                    Some([x0, y0, x1, y1]) => {
                        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                        if !part.clear && part.kind != Kind::Over {
                            pass.set_pipeline(&self.wipe_pipeline);
                            pass.set_bind_group(0, &self.face_bind, &group);
                            pass.draw_list(0..3, 0..1);
                        }
                    }
                }
                // What stands there, as the standing map has it.
                if let Some(still) = still.filter(|_| part.kind == Kind::Over) {
                    pass.set_pipeline(&self.copy_pipeline);
                    pass.set_bind_group(0, &still.binds[face], &[]);
                    pass.draw_list(0..3, 0..1);
                }
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.face_bind, &group);
                let (first, count, tris) = part.draws;
                if count > 0 {
                    pass.set_vertex_buffer(0, self.pool_buf.slice(..));
                    pass.draw_written(&self.args_buf, first as u64 * 16, count, tris);
                }
                let (first, count, tris) = part.pictures;
                if count > 0 {
                    pass.set_pipeline(&self.picture_pipeline);
                    pass.set_bind_group(1, view.groups[1], &[]);
                    pass.set_vertex_buffer(0, self.picture_buf.slice(..));
                    pass.draw_written(&self.args_buf, first as u64 * 16, count, tris);
                }
                if !part.models.is_empty() {
                    pass.set_pipeline(&self.mesh_pipeline);
                    for p in passes {
                        p.draw_lamp_casters(&mut pass, &part.models, job.light.pos);
                    }
                }
            }
        }
    }
}

impl ScenePass for Shadows {
    fn name(&self) -> &'static str {
        "shadow maps"
    }

    /// (The sun's map is handed over whole: `Shadows::sun_map`.)
    fn advanced(&mut self, _b: Option<&super::Build<'_>>) {}

    /// The lights that cast shadows (when the lights change) and the casters
    /// that changed (as the scene and the entity table say), while shadows
    /// are on and some light casts them.
    fn sync(&mut self, s: &mut Sync<'_>) {
        (self.picture, self.made) = (self.picture + 1, 0);
        // (Views that would stand are drawn on till the lamps' maps are up
        // to date.)
        self.version += u64::from(self.turning);
        let scene = &*s.scene;
        // The Effects' lights are packed among the entities' by thing slot
        // (`Gfx::sync_scene`): which there are moves the places after them.
        let fx = &scene.effects.lights;
        let fx_same = fx.len() == self.fx_seen.len()
            && fx
                .iter()
                .zip(&self.fx_seen)
                .all(|((s, _), seen)| *s as usize == *seen);
        if self.lights_seen != Some(scene.lights_version) || !fx_same {
            self.lights_seen = Some(scene.lights_version);
            self.fx_seen = fx.iter().map(|(s, _)| *s as usize).collect();
            self.lights.clear();
            self.stand_ins.clear();
            for (packed, l) in scene.lights.packed().enumerate() {
                let k = sm::packed_place(packed, &self.fx_seen, l.slot as usize);
                let follows = scene.sun_lamps.contains(&l.slot);
                if follows && k < PACKED {
                    self.stand_ins.push(k);
                }
                let Some(filter) = l.shadow else { continue };
                self.lights.push(ShadowLight {
                    key: l.slot,
                    packed: (k < PACKED).then_some(k),
                    pos: [l.row[0], l.row[1], l.row[2]],
                    radius: l.row[7],
                    filter,
                    plane: fio_app::portal_lights::plane(&l.row).unwrap_or(sm::ALL_OF_IT),
                    cone: fio_app::lightgrid::spot_cone(&l.row),
                    follows,
                });
            }
            self.lights_version += 1;
            self.version += 1;
        }
        let wants_sun = self.sun.as_mut().filter(|s| s.want().is_some());
        let sun = wants_sun.is_some();
        let stale = self.sun_box_seen != Some(scene.standing_version);
        if let Some(map) = wants_sun.filter(|_| stale) {
            // The box the map frames: the casters that stand still, whole
            // units (`_env_caster_box`).
            self.sun_box_seen = Some(scene.standing_version);
            let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
            for c in scene.standing_shadow_casters() {
                for i in 0..3 {
                    lo[i] = lo[i].min(c.lo[i] as f64);
                    hi[i] = hi[i].max(c.hi[i] as f64);
                }
            }
            map.frame_box = (lo[0] <= hi[0]).then(|| (lo.map(f64::floor), hi.map(f64::ceil)));
        }
        if !self.enabled || (self.lights.is_empty() && !sun) {
            return;
        }
        let before = self.pool.changes.version();
        let brushes = &mut self.pool;
        let seen = self.scene_seen.replace(scene.caster_changes.version());
        if seen != self.scene_seen {
            match seen.and_then(|v| scene.caster_changes.since(v)) {
                Some(slots) => slots
                    .iter()
                    .for_each(|&slot| brushes.sync_brush(slot, scene.shadow_caster(slot))),
                None => brushes.sync_brushes(scene.shadow_casters()),
            }
            brushes.tidy();
            #[cfg(debug_assertions)]
            if self.checks.due() {
                let holds = || brushes.holds(scene.shadow_casters());
                assert!(fio_prof::tally::aside(holds), "the shadow casters");
            }
        }
        if self.pool.changes.version() != before {
            self.version += 1;
        }
        s.uploaded += self.upload_pool();
    }

    fn key(&self) -> u64 {
        self.version ^ self.sun.as_ref().map_or(0, |s| s.version).rotate_left(32)
    }

    fn stages(&self) -> &'static [Stage] {
        &[]
    }

    fn draw(&self, _stage: Stage, _pass: &mut wgpu::RenderPass<'_>, _view: &View<'_>) {}
}

/// `depth_cube.vert` / `depth_cube.frag`: the caster's world position
/// through the face's matrix; its depth is its distance to the light over
/// the light's reach.
const DEPTH_SHADER: &str = r#"
// (What stands behind `plane` casts no shadow: the wall a portal's light
// comes out of.)
struct Face { m: mat4x4<f32>, light: vec4<f32>, plane: vec4<f32> };
@group(0) @binding(0) var<uniform> face: Face;
fn behind(p: vec3<f32>) -> bool { return dot(face.plane.xyz, p) + face.plane.w < 0.0; }
struct VO { @builtin(position) pos: vec4<f32>, @location(0) wp: vec3<f32> };
@vertex fn depth_vs(@location(0) p: vec3<f32>) -> VO {
    var o: VO;
    o.pos = face.m * vec4<f32>(p, 1.0);
    o.wp = p;
    return o;
}
// A model's: its instance's place too (passes/models.rs).
@vertex fn depth_mesh_vs(@location(0) p: vec3<f32>, @location(4) m0: vec4<f32>, @location(5) m1: vec4<f32>,
                         @location(6) m2: vec4<f32>, @location(7) m3: vec4<f32>) -> VO {
    var o: VO;
    let w = mat4x4<f32>(m0, m1, m2, m3) * vec4<f32>(p, 1.0);
    o.pos = face.m * w;
    o.wp = w.xyz;
    return o;
}
@fragment fn depth_fs(i: VO) -> @builtin(frag_depth) f32 {
    if (behind(i.wp)) { discard; }
    return length(i.wp - face.light.xyz) / face.light.w;
}
// A part of a face put back to nothing, as a cleared map has it: one
// triangle over the scissor's rectangle.
@vertex fn depth_wipe_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(p, 1.0, 1.0);
}
@fragment fn depth_wipe_fs() -> @builtin(frag_depth) f32 {
    return 1.0;
}
"#;

/// [`PictureCorner`] as a vertex.
pub(super) const PICTURE_CORNERS: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<PictureCorner>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Uint32],
};

/// Whether a caster's picture has a hole, by the brush textures' group
/// (`gfx::TexArray`): the lit pass's test, on the picture as it is and never
/// on a smaller level. Those are of what holes and leaves come to together,
/// and from a little way off there would be no hole left.
pub(super) const PICTURE_WGSL: &str = r#"
@group(1) @binding(0) var tex64: texture_2d_array<f32>;
@group(1) @binding(1) var tex128: texture_2d_array<f32>;
@group(1) @binding(2) var tex256: texture_2d_array<f32>;
@group(1) @binding(3) var tex512: texture_2d_array<f32>;
@group(1) @binding(4) var tex1024: texture_2d_array<f32>;
@group(1) @binding(5) var tex2048: texture_2d_array<f32>;
@group(1) @binding(8) var samp: sampler;
@group(1) @binding(9) var tex_map: texture_2d<u32>;
fn tex_slot(id: u32) -> u32 { return textureLoad(tex_map, vec2<u32>(id & 255u, id >> 8u), 0).x; }
struct Picture { @builtin(position) pos: vec4<f32>, @location(0) wp: vec3<f32>, @location(1) uv: vec2<f32>,
                 @location(2) @interpolate(flat) tex_id: u32 };
fn is_hole(uv: vec2<f32>, tex_id: u32) -> bool {
    let l = i32(tex_id & 0xffffu);
    var a: f32;
    switch ((tex_id >> 16u) & 0xffu) {
        case 0u: { a = textureSampleLevel(tex64, samp, uv, l, 0.0).a; }
        case 1u: { a = textureSampleLevel(tex128, samp, uv, l, 0.0).a; }
        case 2u: { a = textureSampleLevel(tex256, samp, uv, l, 0.0).a; }
        case 3u: { a = textureSampleLevel(tex512, samp, uv, l, 0.0).a; }
        case 4u: { a = textureSampleLevel(tex1024, samp, uv, l, 0.0).a; }
        default: { a = textureSampleLevel(tex2048, samp, uv, l, 0.0).a; }
    }
    return a < 0.1;
}
"#;

const DEPTH_PICTURE_SHADER: &str = r#"
@vertex fn depth_picture_vs(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) tex: u32) -> Picture {
    return Picture(face.m * vec4<f32>(p, 1.0), p, uv, tex_slot(tex));
}
@fragment fn depth_picture_fs(i: Picture) -> @builtin(frag_depth) f32 {
    if (is_hole(i.uv, i.tex_id) || behind(i.wp)) { discard; }
    return length(i.wp - face.light.xyz) / face.light.w;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_is_smaller_a_little_way_past_each_step() {
        // In the lamp's reach, and past the first and the second step.
        assert_eq!(
            [
                smaller(0.0, None),
                smaller(600.0, None),
                smaller(2000.0, None)
            ],
            [0, 1, 2]
        );
        // At a step it stays as it was, either way...
        assert_eq!((smaller(600.0, Some(0)), smaller(450.0, Some(1))), (0, 1));
        // ... and changes a little way past it.
        assert_eq!((smaller(620.0, Some(0)), smaller(400.0, Some(1))), (1, 0));
        assert_eq!(smaller(2000.0, Some(0)), 2);
    }

    #[test]
    fn parts_that_meet_are_one_and_many_are_the_face() {
        let l = ShadowLight {
            key: 1,
            packed: Some(0),
            pos: [0.0; 3],
            radius: 1000.0,
            filter: [0.0; 3],
            plane: sm::ALL_OF_IT,
            cone: None,
            follows: false,
        };
        let at = |y: f32, z: f32| ([95.0, y - 5.0, z - 5.0], [105.0, y + 5.0, z + 5.0]);
        let mut stale = Stale::default();
        // Two that overlap as the lamp sees them and one apart, on +X.
        stale.add(vec![at(0.0, 0.0), at(4.0, 0.0), at(0.0, 60.0)], &l);
        assert!(stale.is_stale(0) && !(1..6).any(|f| stale.is_stale(f)));
        let parts = stale.parts(0, &l, 1024).expect("in parts");
        assert_eq!(parts.len(), 2);
        // One that fills most of the face is the face.
        stale.add(vec![([95.0, -90.0, -90.0], [105.0, 90.0, 90.0])], &l);
        assert_eq!(stale.parts(0, &l, 1024), None);
        // And so are more than can be told apart.
        let mut stale = Stale::default();
        let many = (0..40).map(|i| at(-80.0 + 4.0 * i as f32, -80.0 + 4.0 * i as f32));
        stale.add(many.collect(), &l);
        assert!(stale.whole[0]);
    }

    /// One lamp of 4096 among eight has the maps drawn narrower, not at all
    /// beyond what a driver makes in one texture; fewer keep their size.
    #[test]
    fn the_maps_fit_in_one_texture() {
        use super::{fitting, MOST};
        assert_eq!(fitting(4096, 5), 4096);
        assert_eq!(fitting(4096, 6), 3072);
        assert_eq!(fitting(2048, 8), 2048);
        for slots in 1..=64 {
            let s = u64::from(fitting(8192, slots));
            assert!(s * s * 24 * u64::from(slots) <= MOST);
        }
    }
}
