//! Water brushes (`draw_water_brushes`, Classic and Advanced alike): after
//! the trigger volumes and before the sprites, each box of water drawn in
//! its unit box (`translate * scale` of its AABB) as Python draws it, or
//! its own faces when it is angled or turned; touching brushes as one
//! surface (`fio_app::water_joins`): its
//! four walls (unless `water_plane`), then its surface as a 64 x 64 grid
//! the Gerstner waves displace (`water.vert`), shaded by `water.frag`:
//! the frame behind it refracted (copied before the first water, as the
//! glass's copy), ripples from `water_normal.png`, the body colour, the
//! map's sky panorama reflected (else the procedural sky), no lamps (see `water_fs`),
//! sun glints and foam; high-quality water also reads the copied depth
//! for absorption, caustics, shore foam and reflections of the scene
//! traced on screen. Blended (`SRC_ALPHA`), depth tested, not written, no
//! culling, back to front. Advanced reads the copy as display colour and
//! writes scene light (`hdr.classic_source`).
//!
//! Animated: while water is drawn its clock moves every frame (Python's
//! `time`, seconds since the view started).

use fio_app::drawn::{self, Draw as _};
use fio_app::graphics::Knob;
use std::ops::Range;

use fio_world::ObjectRef;

use super::{Both, Build, EffectShare, Read, Reads, ScenePass, Sides, SkyShare, Stage, Sync, View};

/// The surface grid's cells a side (`_create_water_surface_vao`).
const GRID: u32 = 64;
/// ... of which every one is a corner of its triangles, every second or every
/// fourth (`Knob::WaterGrid`): one after the other in the index buffer.
const GRID_STEPS: [u32; 3] = [1, 2, 4];

/// The indices of the surface with `cells` to a side.
fn grid_of(cells: u32) -> Range<u32> {
    let mut first = 0;
    for step in GRID_STEPS {
        let n = (GRID / step).pow(2) * 6;
        if GRID / step <= cells {
            return first..first + n;
        }
        first += n;
    }
    0..GRID * GRID * 6
}
/// Floats a vertex: position, normal, texture coordinates.
const VERTEX: usize = 8;
/// Floats a water's record (`WaterB`).
const RECORD: usize = 28;
/// Effects one water pass reflects (`MAX_REFLECTED_EFFECTS`).
const MAX_EFFECTS: usize = 4;
/// How far across the water an effect's reflection is looked for, as a
/// multiple of its height above the surface (`EFFECT_REFLECTION_REACH`).
const EFFECT_REACH: f32 = 4.0;

/// `geometry.CUBE_VERTICES`: the unit cube Python's brushes are drawn
/// from (its first 24 vertices are the four walls).
#[rustfmt::skip]
const CUBE: [f32; 288] = [
    -0.5,-0.5,-0.5, 0.0,0.0,-1.0, 0.0,0.0,  0.5,-0.5,-0.5, 0.0,0.0,-1.0, 1.0,0.0,  0.5,0.5,-0.5, 0.0,0.0,-1.0, 1.0,1.0,
    0.5,0.5,-0.5, 0.0,0.0,-1.0, 1.0,1.0,  -0.5,0.5,-0.5, 0.0,0.0,-1.0, 0.0,1.0,  -0.5,-0.5,-0.5, 0.0,0.0,-1.0, 0.0,0.0,
    -0.5,-0.5,0.5, 0.0,0.0,1.0, 0.0,0.0,  0.5,0.5,0.5, 0.0,0.0,1.0, 1.0,1.0,  0.5,-0.5,0.5, 0.0,0.0,1.0, 1.0,0.0,
    0.5,0.5,0.5, 0.0,0.0,1.0, 1.0,1.0,  -0.5,-0.5,0.5, 0.0,0.0,1.0, 0.0,0.0,  -0.5,0.5,0.5, 0.0,0.0,1.0, 0.0,1.0,
    -0.5,0.5,0.5, -1.0,0.0,0.0, 1.0,0.0,  -0.5,-0.5,-0.5, -1.0,0.0,0.0, 0.0,1.0,  -0.5,0.5,-0.5, -1.0,0.0,0.0, 1.0,1.0,
    -0.5,-0.5,-0.5, -1.0,0.0,0.0, 0.0,1.0,  -0.5,0.5,0.5, -1.0,0.0,0.0, 1.0,0.0,  -0.5,-0.5,0.5, -1.0,0.0,0.0, 0.0,0.0,
    0.5,0.5,0.5, 1.0,0.0,0.0, 1.0,0.0,  0.5,0.5,-0.5, 1.0,0.0,0.0, 1.0,1.0,  0.5,-0.5,-0.5, 1.0,0.0,0.0, 0.0,1.0,
    0.5,-0.5,-0.5, 1.0,0.0,0.0, 0.0,1.0,  0.5,-0.5,0.5, 1.0,0.0,0.0, 0.0,0.0,  0.5,0.5,0.5, 1.0,0.0,0.0, 1.0,0.0,
    -0.5,-0.5,-0.5, 0.0,-1.0,0.0, 0.0,1.0,  0.5,-0.5,0.5, 0.0,-1.0,0.0, 1.0,0.0,  0.5,-0.5,-0.5, 0.0,-1.0,0.0, 1.0,1.0,
    0.5,-0.5,0.5, 0.0,-1.0,0.0, 1.0,0.0,  -0.5,-0.5,-0.5, 0.0,-1.0,0.0, 0.0,1.0,  -0.5,-0.5,0.5, 0.0,-1.0,0.0, 0.0,0.0,
    -0.5,0.5,-0.5, 0.0,1.0,0.0, 0.0,1.0,  0.5,0.5,-0.5, 0.0,1.0,0.0, 1.0,1.0,  0.5,0.5,0.5, 0.0,1.0,0.0, 1.0,0.0,
    0.5,0.5,0.5, 0.0,1.0,0.0, 1.0,0.0,  -0.5,0.5,0.5, 0.0,1.0,0.0, 0.0,0.0,  -0.5,0.5,-0.5, 0.0,1.0,0.0, 0.0,1.0,
];

pub struct Water {
    pipe: Both<crate::later::RenderPipeline>,
    device: wgpu::Device,
    /// Whether it reflects fires and explosions (`card::Classic`).
    fires: bool,
    /// The cube, then the surface grid.
    geometry: wgpu::Buffer,
    grid_index: wgpu::Buffer,
    grid: Range<u32>,
    own_layout: wgpu::BindGroupLayout,
    normal_map: wgpu::TextureView,
    /// Simple lighting's and full's ([`normal_sampler`]).
    normal_samp: Both<wgpu::Sampler>,
    pano_samp: wgpu::Sampler,
    /// A 1x1 stand-in while the map has no panorama.
    no_pano: wgpu::TextureView,
    params: wgpu::Buffer,
    records: Option<wgpu::Buffer>,
    /// The panorama reflected (or the stand-in).
    pano: Option<wgpu::TextureView>,
    /// The bind group (with each renderer's normal-map sampler).
    bind: Option<Both<wgpu::BindGroup>>,
    /// The vertices and triangles of water that is no unit box: the walls
    /// and surface of touching brushes, the faces of angled ones.
    mesh: Option<wgpu::Buffer>,
    mesh_index: Option<wgpu::Buffer>,
    /// The waters drawn: each a brush, or a body of touching ones.
    /// The probes' pictures, a pair of groups for each, and what their
    /// waters read (`params`, reflecting a picture); their version taken.
    probes: Vec<wgpu::TextureView>,
    probe_binds: Vec<Both<wgpu::BindGroup>>,
    probe_params: wgpu::Buffer,
    /// Drawn without a copy of the frame (`Knob::Water`).
    plain: bool,
    /// `normal_map` is the ripples' picture, not a texel (`Knob::Ripples`).
    rippled: bool,
    probes_seen: u64,
    waters: Vec<Body>,
    /// How many brushes those are of.
    brushes: usize,
    /// Moves when `waters` are made again, and their order back to front.
    made: u64,
    order: super::Order,
    sky: std::sync::Arc<std::sync::Mutex<SkyShare>>,
    /// The water's version, `filtered_version` and the sky's version taken.
    seen: Option<(u64, u64, u64, bool, bool)>,
    reflect_sky: bool,
    version: u64,
    /// The Effects' animations (the effects pass's), a 1x1 stand-in for an
    /// empty slot, the sampler, and the reflected effects' quads.
    fx: std::sync::Arc<std::sync::Mutex<EffectShare>>,
    no_frames: wgpu::TextureView,
    fx_samp: wgpu::Sampler,
    fx_params: wgpu::Buffer,
    /// The animation bound in each slot, and how many are reflected.
    fx_slots: [Option<usize>; MAX_EFFECTS],
    fx_views: [Option<wgpu::TextureView>; MAX_EFFECTS],
    fx_count: usize,
    /// The waters' bounds together (low corner, high corner).
    bounds: ([f32; 3], [f32; 3]),
}

/// One water: where it stands (for the order back to front) and what it is
/// drawn of, in order: every wall, then every surface.
struct Body {
    centre: [f64; 3],
    /// Its box, and whether it is of touching brushes.
    reach: ([f64; 3], [f64; 3], bool),
    /// The reflection probe it reflects instead of the sky.
    probe: Option<usize>,
    parts: Vec<(Part, u32)>,
}

/// What a draw of a water takes, with its record.
#[derive(Clone)]
enum Part {
    /// The unit box's four walls.
    Walls,
    /// Its surface, a grid.
    Grid,
    /// Vertices of the mesh.
    Faces(Range<u32>),
    /// Triangles of the mesh over the vertices from the second on.
    Surface(Range<u32>, i32),
}

/// A record's kind (`WaterB.e.y`): a unit box, a stitched surface, a
/// stitched brush's walls, an angled brush's faces.
const BOX: f32 = 0.0;
const STITCHED: f32 = 1.0;
const WALLS: f32 = 2.0;
const ANGLED: f32 = 3.0;

/// `tessellate_geo` for water: an angled brush's faces in its unit box, its
/// flat top last: the vertices, how many are not the top's, and whether the
/// top covers the box's whole footprint (the grid is drawn instead).
fn angled(p: &fio_app::see_through::Pane) -> (Vec<[f32; VERTEX]>, usize, bool) {
    let unit = |v: &[f32]| {
        [0, 1, 2].map(|a| ((f64::from(v[a]) - p.centre[a]) / p.size[a].max(1e-9)) as f32)
    };
    let is_top = |t: &[fio_app::see_through::Vertex]| {
        t[0][4] >= 0.999 && t.iter().all(|v| unit(v)[1] > 0.5 - 1.0e-3)
    };
    let mut out = Vec::with_capacity(p.tris.len());
    let mut area = 0.0;
    let mut sides = 0;
    for top in [false, true] {
        for t in p.tris.chunks_exact(3).filter(|t| is_top(t) == top) {
            let n = [t[0][3], t[0][4], t[0][5]];
            // The coordinate only moves the ripples' noise: across the two
            // axes the face is widest on.
            let (a, b) = if n[1].abs() > 0.7 {
                (0, 2)
            } else if n[0].abs() > n[2].abs() {
                (2, 1)
            } else {
                (0, 1)
            };
            for v in t {
                let l = unit(v);
                // The normal the shader's (over the size) turns back.
                let m = [0, 1, 2].map(|k| n[k] * p.size[k] as f32);
                out.push([l[0], l[1], l[2], m[0], m[1], m[2], l[a] + 0.5, l[b] + 0.5]);
            }
            if top {
                let l = [unit(&t[0]), unit(&t[1]), unit(&t[2])];
                area += 0.5
                    * ((l[1][0] - l[0][0]) * (l[2][2] - l[0][2])
                        - (l[2][0] - l[0][0]) * (l[1][2] - l[0][2]))
                        .abs();
            }
        }
        if !top {
            sides = out.len();
        }
    }
    (out, sides, area >= 0.999)
}

/// `waveAmp`: the authored height (a percentage above 2), within the box
/// and 30 units.
fn wave_height(p: &fio_app::see_through::Pane) -> f32 {
    let mut h = p.params[2];
    if h > 2.0 {
        h /= 100.0;
    }
    let amp = if p.params[3] != 0.0 { h * 30.0 } else { 1.2 };
    amp.min(p.size[1] as f32 * 0.45).min(30.0)
}

fn pipe(b: &Build<'_>, own_layout: &wgpu::BindGroupLayout) -> crate::later::RenderPipeline {
    let module = b.module("water", &shader(b.card.water_fires));
    let layout = b.layout("water", &[own_layout]);
    let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
    b.device
        .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("water"),
            layout: Some(&layout),
            vertex: crate::later::VertexState {
                module: &module,
                entry_point: Some("water_vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: (VERTEX * 4) as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(crate::later::FragmentState {
                module: &module,
                entry_point: Some(&b.fs("water_fs")),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: b.format,
                    blend: Some(if b.hd {
                        wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
                    } else {
                        wgpu::BlendState::ALPHA_BLENDING
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: Some(b.depth(false)),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
}

/// The pass's WGSL; without `fires`, water that reflects none reads none of
/// their textures.
fn shader(fires: bool) -> String {
    if fires {
        return SHADER.to_owned();
    }
    let (before, rest) = SHADER.split_once("//#fires\n").expect("marked");
    let (_, after) = rest.split_once("//#/fires\n").expect("marked");
    format!("{before}{after}")
}

/// `water_normal.png`'s sampler: less of a slant's sharpness where the view is
/// lit simply.
fn normal_sampler(d: &wgpu::Device, hd: bool) -> wgpu::Sampler {
    d.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("water normal"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: if hd { 8 } else { 2 },
        ..Default::default()
    })
}

/// The bindings of the reflected effects' frames.
const FIRE_FRAMES: std::ops::RangeInclusive<u32> = 10..=13;

impl Water {
    pub fn new(
        b: &Build<'_>,
        sky: std::sync::Arc<std::sync::Mutex<SkyShare>>,
        fx: std::sync::Arc<std::sync::Mutex<EffectShare>>,
    ) -> Water {
        let d = b.device;
        let tex2d = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let frames = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let samp = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let entries = [
            // (The frame copy and depth are the view's: `frame_colour`,
            // `frame_depth`.) The ripples, the sky, the waters, the clock.
            tex2d(3),
            samp(4),
            tex2d(5),
            samp(6),
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 8,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            // The reflected effects: their quads, their frames.
            wgpu::BindGroupLayoutEntry {
                binding: 9,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            frames(10),
            frames(11),
            frames(12),
            frames(13),
            samp(14),
        ];
        let fires = b.card.water_fires;
        let entries: Vec<_> = (entries.into_iter())
            .filter(|e| fires || !FIRE_FRAMES.contains(&e.binding))
            .collect();
        let own_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water"),
            entries: &entries,
        });
        // The cube, then the grid (`_create_water_surface_vao`).
        let mut verts: Vec<f32> = CUBE.to_vec();
        let n = GRID;
        for j in 0..=n {
            let z = j as f32 / n as f32 - 0.5;
            for i in 0..=n {
                let x = i as f32 / n as f32 - 0.5;
                verts.extend([
                    x,
                    0.5,
                    z,
                    0.0,
                    1.0,
                    0.0,
                    i as f32 / n as f32,
                    j as f32 / n as f32,
                ]);
            }
        }
        let mut idx: Vec<u32> = Vec::with_capacity((n * n * 8) as usize);
        for s in GRID_STEPS {
            for j in (0..n).step_by(s as usize) {
                for i in (0..n).step_by(s as usize) {
                    let a = j * (n + 1) + i;
                    let c = a + s * (n + 1);
                    idx.extend([a, c, a + s, a + s, c, c + s]);
                }
            }
        }
        let geometry = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water geometry"),
            size: (verts.len() * 4) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        b.queue
            .write_buffer(&geometry, 0, bytemuck::cast_slice(&verts));
        let grid_index = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water grid"),
            size: (idx.len() * 4) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        b.queue
            .write_buffer(&grid_index, 0, bytemuck::cast_slice(&idx));
        // `water_normal.png` (`load_texture`: bottom row first, repeated,
        // mipmapped, trilinear) comes with the first water.
        let normal_map = solid(d, b.queue, [128, 128, 255, 255]);
        let pano_samp = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water sky"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let no_pano = solid(d, b.queue, [0, 0, 0, 255]);
        let no_frames =
            solid(d, b.queue, [0, 0, 0, 0])
                .texture()
                .create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                });
        Water {
            pipe: Both::new(pipe(b, &own_layout)),
            device: wgpu::Device::clone(d),
            fires,
            geometry,
            grid_index,
            grid: grid_of(GRID),
            own_layout,
            normal_map,
            normal_samp: Both::new(normal_sampler(d, false)),
            pano_samp,
            no_pano,
            params: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("water"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            records: None,
            pano: None,
            bind: None,
            plain: false,
            rippled: false,
            probe_params: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("water by a probe"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            probes: Vec::new(),
            probe_binds: Vec::new(),
            probes_seen: 0,
            mesh: None,
            mesh_index: None,
            waters: Vec::new(),
            brushes: 0,
            made: 0,
            order: Default::default(),
            sky,
            seen: None,
            reflect_sky: false,
            version: 0,
            fx,
            no_frames,
            fx_samp: d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("water effects"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            fx_params: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("water effects"),
                size: (MAX_EFFECTS * 32) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            fx_slots: [None; MAX_EFFECTS],
            fx_views: Default::default(),
            fx_count: 0,
            bounds: ([0.0; 3], [0.0; 3]),
        }
    }
}

/// A 1x1 texture of `rgba`.
fn solid(d: &wgpu::Device, q: &crate::uploads::Queue, rgba: [u8; 4]) -> wgpu::TextureView {
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("water stand-in"),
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
    q.write_texture(
        t.as_image_copy(),
        &rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: None,
        },
        t.size(),
    );
    t.create_view(&Default::default())
}

/// `assets/textures/water_normal.png` as `load_texture` holds it: turned
/// over (bottom row first), with its mipmaps (each level the mean of the
/// four texels above it, as `glGenerateMipmap`'s box filter). Missing:
/// flat (`default.png`'s white, as Python falls back to).
fn load_normal_map(d: &wgpu::Device, q: &crate::uploads::Queue) -> wgpu::TextureView {
    let root = fio_sim::assets::default_project_root();
    let img = ["assets/textures/water_normal.png"]
        .iter()
        .find_map(|p| image::open(root.join(p)).ok())
        .map(|i| image::imageops::flip_vertical(&i.to_rgba8()));
    let Some(img) = img else {
        return solid(d, q, [255; 4]);
    };
    let (mut w, mut h) = img.dimensions();
    let levels = 32 - w.max(h).leading_zeros();
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("water normal"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut px: Vec<u8> = img.into_raw();
    for level in 0..levels {
        q.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &px,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                for c in 0..4 {
                    let at = |xx: u32, yy: u32| {
                        px[((yy.min(h - 1) * w + xx.min(w - 1)) * 4 + c) as usize] as u32
                    };
                    let s = at(2 * x, 2 * y)
                        + at(2 * x + 1, 2 * y)
                        + at(2 * x, 2 * y + 1)
                        + at(2 * x + 1, 2 * y + 1);
                    next[((y * nw + x) * 4 + c) as usize] = ((s + 2) / 4) as u8;
                }
            }
        }
        px = next;
        w = nw;
        h = nh;
    }
    t.create_view(&Default::default())
}

/// Write `bytes` to the buffer kept in `held`, made (larger) when it does
/// not fit. Returns the bytes written.
fn keep(
    d: &wgpu::Device,
    q: &crate::uploads::Queue,
    held: &mut Option<wgpu::Buffer>,
    label: &str,
    usage: wgpu::BufferUsages,
    bytes: &[u8],
) -> usize {
    if held.as_ref().is_none_or(|b| b.size() < bytes.len() as u64) {
        *held = None;
    }
    let buffer = held.get_or_insert_with(|| {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (bytes.len() as u64).next_power_of_two(),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    });
    q.write_buffer(buffer, 0, bytes);
    bytes.len()
}

impl Water {
    /// The bind group, from what sync holds.
    /// `_water_probe_textures`: the probe each water reflects, one for a
    /// body of touching brushes. (Until its picture is taken: the sky.)
    fn pick_probes(&mut self, s: &Sync<'_>) {
        use fio_app::water_joins::{body_probe, nearest_probe};
        let held = &s.probes.held;
        let probes: Vec<_> = held.iter().map(|h| h.probe).collect();
        let had = !self.probes.is_empty();
        self.probes = held.iter().map(|h| h.view.clone()).collect();
        for b in &mut self.waters {
            let (lo, hi, touching) = b.reach;
            b.probe = if touching {
                body_probe(lo, hi, &probes)
            } else {
                nearest_probe(b.centre, &probes)
            };
        }
        if self.waters.iter().all(|b| b.probe.is_none()) {
            self.probes.clear();
        }
        if had || !self.probes.is_empty() {
            self.rebind(s.device);
        }
    }

    fn rebind(&mut self, device: &wgpu::Device) {
        self.bind = None;
        let Some(records) = &self.records else { return };
        if self.waters.is_empty() {
            return;
        }
        let pano = self.pano.as_ref().unwrap_or(&self.no_pano);
        let tv = wgpu::BindingResource::TextureView;
        let frames = |k: usize| tv(self.fx_views[k].as_ref().unwrap_or(&self.no_frames));
        let bind =
            |normal_samp: &wgpu::Sampler, pano: &wgpu::TextureView, params: &wgpu::Buffer| {
                let entries = [
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: tv(&self.normal_map),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(normal_samp),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(pano),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Sampler(&self.pano_samp),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: records.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 8,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 9,
                        resource: self.fx_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 10,
                        resource: frames(0),
                    },
                    wgpu::BindGroupEntry {
                        binding: 11,
                        resource: frames(1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 12,
                        resource: frames(2),
                    },
                    wgpu::BindGroupEntry {
                        binding: 13,
                        resource: frames(3),
                    },
                    wgpu::BindGroupEntry {
                        binding: 14,
                        resource: wgpu::BindingResource::Sampler(&self.fx_samp),
                    },
                ];
                let entries: Vec<_> = (entries.into_iter())
                    .filter(|e| self.fires || !FIRE_FRAMES.contains(&e.binding))
                    .collect();
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("water"),
                    layout: &self.own_layout,
                    entries: &entries,
                })
            };
        let pair = |pano: &wgpu::TextureView, params: &wgpu::Buffer| {
            self.normal_samp.map(|samp| bind(samp, pano, params))
        };
        self.bind = Some(pair(pano, &self.params));
        self.probe_binds = self
            .probes
            .iter()
            .map(|p| pair(p, &self.probe_params))
            .collect();
    }
}

impl Water {
    /// The Effects the water reflects directly (`draw_water_brushes`'s
    /// `_reflected_effects`): of the nearest few drawn this frame, those
    /// above the water and near it, nearest first; their quads uploaded
    /// (they move with every frame of their animation), their animations
    /// bound (only when which ones changes).
    fn sync_effects(&mut self, s: &mut Sync<'_>) {
        let fx = &s.scene.effects;
        let (lo, hi) = self.bounds;
        let first = fx.fires.len().saturating_sub(MAX_EFFECTS);
        let anim_of = |i: usize| {
            fx.fire_runs
                .iter()
                .find(|r| (r.1 as usize..(r.1 + r.2) as usize).contains(&i))
                .map(|r| r.0)
        };
        let mut slots = [None; MAX_EFFECTS];
        let mut quads = [0.0f32; MAX_EFFECTS * 8];
        let mut count = 0;
        for i in (first..fx.fires.len()).rev() {
            let e = &fx.fires[i];
            let (c, w, h) = (e.pos, e.size[0], e.size[1]);
            let height = c[1] - hi[1];
            let dx = (lo[0] - c[0]).max(c[0] - hi[0]).max(0.0);
            let dz = (lo[2] - c[2]).max(c[2] - hi[2]).max(0.0);
            let reach = EFFECT_REACH * (height + h);
            if height <= -h || dx * dx + dz * dz >= reach * reach {
                continue;
            }
            let Some(anim) = anim_of(i) else { continue };
            slots[count] = Some(anim);
            quads[count * 4..count * 4 + 4].copy_from_slice(&[c[0], c[1], c[2], w * 0.5]);
            let at = MAX_EFFECTS * 4 + count * 4;
            quads[at..at + 4].copy_from_slice(&[h * 0.5, e.frame as f32, 0.0, 0.0]);
            count += 1;
        }
        let views = {
            let share = self.fx.lock().expect("effect share");
            slots.map(|a| a.and_then(|a| share.anims.get(a).cloned()))
        };
        // An animation not uploaded yet is not reflected yet.
        let count = (0..count).take_while(|&k| views[k].is_some()).count();
        self.fx_count = count;
        if count > 0 {
            s.queue
                .write_buffer(&self.fx_params, 0, bytemuck::cast_slice(&quads));
            s.uploaded += quads.len() * 4;
        }
        let slots = std::array::from_fn(|k| if k < count { slots[k] } else { None });
        if slots != self.fx_slots {
            self.fx_slots = slots;
            self.fx_views =
                std::array::from_fn(|k| if k < count { views[k].clone() } else { None });
            self.rebind(s.device);
        }
    }
}

impl ScenePass for Water {
    fn name(&self) -> &'static str {
        "water"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.pipe.set_advanced(b.map(|b| pipe(b, &self.own_layout)));
        (self.normal_samp).set_advanced(b.map(|b| normal_sampler(b.device, true)));
        self.rebind(&self.device.clone());
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let (pano, sky_version) = {
            let share = self.sky.lock().expect("sky share");
            (share.pano.clone(), share.version)
        };
        self.grid = grid_of(s.scene.graphics.get(Knob::WaterGrid) as u32);
        let detail = s.scene.graphics.get(Knob::Water);
        let (cheap, plain) = (s.scene.water_cheap || detail < 2.0, detail < 1.0);
        self.plain = plain;
        let version = s.scene.see_through.versions[fio_app::see_through::Kind::Water as usize];
        let key = (version, s.scene.filtered_version, sky_version, cheap, plain);
        let fresh = self.seen != Some(key);
        if self.seen != Some(key) {
            self.seen = Some(key);
            self.waters.clear();
            self.made += 1;
            let mut data: Vec<f32> = Vec::new();
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            let mut mesh: Vec<[f32; VERTEX]> = Vec::new();
            let mut index: Vec<u32> = Vec::new();
            let filtered = &s.scene.filtered;
            let panes: Vec<&fio_app::see_through::Pane> = s
                .scene
                .see_through
                .water
                .values()
                .filter(|p| !filtered.contains(&ObjectRef::Brush(p.handle)))
                .collect();
            self.brushes = panes.len();
            // One draw's record; `frame`: what the surface's own coordinate
            // runs over (its body's box: low corner, size).
            let mut record = |p: &fio_app::see_through::Pane, kind: f32, frame: [f32; 4]| -> u32 {
                let size = p.size.map(|v| v as f32);
                let w = &p.water;
                data.extend([
                    p.centre[0] as f32,
                    p.centre[1] as f32,
                    p.centre[2] as f32,
                    wave_height(p),
                ]);
                data.extend([size[0], size[1], size[2], w.spread]);
                data.extend([
                    p.colour[0],
                    p.colour[1],
                    p.colour[2],
                    if w.emissive { 1.0 } else { 0.0 },
                ]);
                data.extend([p.params[0], p.params[1], p.params[4], p.params[5].max(1.0)]);
                data.extend([
                    p.params[6].clamp(0.0, 1.0),
                    if w.high_quality && !cheap { 1.0 } else { 0.0 },
                    w.flow[0],
                    w.flow[1],
                ]);
                data.extend([if w.plane { 1.0 } else { 0.0 }, kind, 0.0, 0.0]);
                data.extend(frame);
                (data.len() / RECORD - 1) as u32
            };
            for p in &panes {
                for k in 0..3 {
                    lo[k] = lo[k].min((p.centre[k] - p.size[k] * 0.5) as f32);
                    hi[k] = hi[k].max((p.centre[k] + p.size[k] * 0.5) as f32);
                }
            }
            // Touching brushes: one surface.
            let boxes: Vec<_> = panes
                .iter()
                .map(|p| fio_app::water_caustics::box_of(p))
                .collect();
            let touching = fio_app::water_joins::contacts(&boxes);
            let mut joined = vec![false; panes.len()];
            for body in fio_app::water_joins::bodies(&boxes, touching.iter().map(|c| (c.a, c.b))) {
                let looks: Vec<_> = panes
                    .iter()
                    .map(|p| fio_app::water_joins::Look {
                        amp: f64::from(wave_height(p)),
                        spread: f64::from(p.water.spread),
                        flow: p.water.flow.map(f64::from),
                    })
                    .collect();
                let size = [0, 1, 2].map(|k| body.hi[k] - body.lo[k]);
                let frame = [
                    body.lo[0] as f32,
                    body.lo[2] as f32,
                    size[0] as f32,
                    size[2] as f32,
                ];
                let (mut walls, mut tops) = (Vec::new(), Vec::new());
                let parts = fio_app::water_joins::stitch(&boxes, &looks, &touching, &body);
                for (&k, part) in body.brushes.iter().zip(parts) {
                    joined[k] = true;
                    if !panes[k].water.plane && !part.walls.is_empty() {
                        let first = mesh.len() as u32;
                        mesh.extend(&part.walls);
                        walls.push((
                            Part::Faces(first..mesh.len() as u32),
                            record(panes[k], WALLS, frame),
                        ));
                    }
                    let (vertex, first) = (mesh.len() as i32, index.len() as u32);
                    mesh.extend(&part.top);
                    index.extend(&part.index);
                    tops.push((
                        Part::Surface(first..index.len() as u32, vertex),
                        record(panes[k], STITCHED, frame),
                    ));
                }
                walls.append(&mut tops);
                self.waters.push(Body {
                    centre: [0, 1, 2].map(|k| (body.lo[k] + body.hi[k]) * 0.5),
                    reach: (body.lo, body.hi, true),
                    probe: None,
                    parts: walls,
                });
            }
            for p in panes
                .iter()
                .zip(&joined)
                .filter(|(_, j)| !**j)
                .map(|(p, _)| p)
            {
                let mut parts = Vec::new();
                if p.convex || p.water.turned {
                    let (faces, sides, full) = angled(p);
                    let first = mesh.len() as u32;
                    let (split, end) = (first + sides as u32, first + faces.len() as u32);
                    mesh.extend(&faces);
                    let r = record(p, ANGLED, [0.0; 4]);
                    if !p.water.plane && split > first {
                        parts.push((Part::Faces(first..split), r));
                    }
                    if full {
                        parts.push((Part::Grid, r));
                    } else if end > split {
                        parts.push((Part::Faces(split..end), r));
                    } else if p.water.plane {
                        parts.push((Part::Faces(first..end), r));
                    }
                } else {
                    let r = record(p, BOX, [0.0; 4]);
                    if !p.water.plane {
                        parts.push((Part::Walls, r));
                    }
                    parts.push((Part::Grid, r));
                }
                let half = p.size.map(|v| v * 0.5);
                let reach = (
                    [0, 1, 2].map(|k| p.centre[k] - half[k]),
                    [0, 1, 2].map(|k| p.centre[k] + half[k]),
                    false,
                );
                self.waters.push(Body {
                    centre: p.centre,
                    reach,
                    probe: None,
                    parts,
                });
            }
            if !mesh.is_empty() {
                let usage = wgpu::BufferUsages::VERTEX;
                s.uploaded += keep(
                    s.device,
                    s.queue,
                    &mut self.mesh,
                    "water mesh",
                    usage,
                    bytemuck::cast_slice(&mesh),
                );
            }
            if !index.is_empty() {
                let usage = wgpu::BufferUsages::INDEX;
                s.uploaded += keep(
                    s.device,
                    s.queue,
                    &mut self.mesh_index,
                    "water triangles",
                    usage,
                    bytemuck::cast_slice(&index),
                );
            }
            self.bounds = (lo, hi);
            self.bind = None;
            if !data.is_empty() {
                let bytes: &[u8] = bytemuck::cast_slice(&data);
                s.uploaded += keep(
                    s.device,
                    s.queue,
                    &mut self.records,
                    "water records",
                    wgpu::BufferUsages::STORAGE,
                    bytes,
                );
                self.reflect_sky = pano.is_some();
                self.pano = pano;
                self.rebind(s.device);
            }
        }
        let ripples = s.scene.graphics.on(Knob::Ripples);
        let rippled = ripples && (self.rippled || !self.waters.is_empty());
        if self.rippled != rippled {
            self.rippled = rippled;
            self.normal_map = match rippled {
                true => load_normal_map(s.device, s.queue),
                false => solid(s.device, s.queue, [128, 128, 255, 255]),
            };
            self.rebind(s.device);
        }
        if self.waters.is_empty() {
            return;
        }
        if fresh || self.probes_seen != s.probes.version {
            self.probes_seen = s.probes.version;
            self.pick_probes(s);
        }
        self.sync_effects(s);
        // (Its clock moves every frame: `U.fog_col.w`.)
        let mirrors = !s.scene.no_reflections && s.scene.graphics.on(Knob::ScreenReflections);
        let p = |sky: bool| {
            [
                if plain { 1.0 } else { 0.0 },
                if sky { 1.0 } else { 0.0 },
                if mirrors { 1.0 } else { 0.0 },
                self.fx_count as f32,
            ]
        };
        s.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&p(self.reflect_sky)));
        s.uploaded += 16;
        if !self.probes.is_empty() {
            s.queue
                .write_buffer(&self.probe_params, 0, bytemuck::cast_slice(&p(true)));
            s.uploaded += 16;
        }
        self.version += 1;
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn shown(&self, display: fio_app::brush_shapes::Display) -> bool {
        use fio_app::brush_shapes::Display;
        matches!(display, Display::Textured | Display::Overlay)
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Blended]
    }

    /// The frame behind it and its depth (`_capture_glass_scene`,
    /// `_capture_scene_depth`).
    fn reads(&self, r: &mut Reads, sides: &Sides) {
        // (Its waves rise 30 units at most: `wave_height`.)
        let (lo, hi) = (
            self.bounds.0.map(|v| v - 32.0),
            self.bounds.1.map(|v| v + 32.0),
        );
        if !self.waters.is_empty() && !self.plain && sides.see(lo, hi) {
            r.before(Stage::Blended, Read::COLOUR | Read::DEPTH);
        }
    }

    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        let (eye, waters) = (view.cam.pos, &self.waters);
        self.order.make(eye, self.made, waters.len(), |i| {
            super::across(waters[i].centre, eye)
        });
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let Some(bind) = &self.bind else { return };
        if self.waters.is_empty() {
            return;
        }
        let order = self.order.of(view.cam.pos, self.made);
        drawn::brushes(self.brushes);
        pass.set_pipeline(self.pipe.of(view.hd));
        let grid = self.grid.clone();
        // Which buffers are bound: the unit box's, or the mesh's.
        let mut own = None;
        // The sky, or which probe's picture. (A probe's own view: the sky.)
        let mut reflects: Option<Option<usize>> = None;
        for (part, record, probe) in order
            .iter()
            .map(|&i| &self.waters[i as usize])
            .flat_map(|b| b.parts.iter().map(|(p, r)| (p, r, b.probe)))
        {
            let probe = probe.filter(|&i| {
                !view.probe
                    && i < self.probe_binds.len()
                    && view.probes.held.get(i).is_some_and(|h| h.taken)
            });
            if reflects != Some(probe) {
                reflects = Some(probe);
                let bind = probe.map_or(bind, |i| &self.probe_binds[i]);
                pass.set_bind_group(3, bind.of(view.hd), &[]);
            }
            let instance = *record..record + 1;
            let meshed = matches!(part, Part::Faces(_) | Part::Surface(..));
            if own != Some(meshed) {
                own = Some(meshed);
                let (vertices, triangles) = if meshed {
                    (self.mesh.as_ref(), self.mesh_index.as_ref())
                } else {
                    (Some(&self.geometry), Some(&self.grid_index))
                };
                let Some(vertices) = vertices else { continue };
                pass.set_vertex_buffer(0, vertices.slice(..));
                if let Some(t) = triangles {
                    pass.set_index_buffer(t.slice(..), wgpu::IndexFormat::Uint32);
                }
            }
            match part {
                Part::Walls => pass.draw_list(0..24, instance),
                Part::Grid => pass.draw_list_indexed(grid.clone(), 36, instance),
                Part::Faces(v) => pass.draw_list(v.clone(), instance),
                Part::Surface(t, vertex) => pass.draw_list_indexed(t.clone(), *vertex, instance),
            }
        }
    }
}

const SHADER: &str = r#"
@group(3) @binding(3) var normal_map: texture_2d<f32>;
@group(3) @binding(4) var normal_samp: sampler;
@group(3) @binding(5) var sky_pano: texture_2d<f32>;
@group(3) @binding(6) var sky_samp: sampler;
// One water: centre, wave height; size, wave spacing; tint, emissive;
// opacity, Fresnel, distortion, refraction index; roughness, high
// quality, flow velocity (x, z); surface only, kind (0 a unit box, 1 a
// stitched surface, 2 a stitched brush's walls, 3 an angled brush); its
// body's low corner and size across the ground.
struct WaterB { c: vec4<f32>, s: vec4<f32>, t: vec4<f32>, p: vec4<f32>, q: vec4<f32>, e: vec4<f32>, f: vec4<f32> };
@group(3) @binding(7) var<storage, read> waters: array<WaterB>;
// (free), reflect the panorama, reflections of the scene on, effects
// reflected.
@group(3) @binding(8) var<uniform> wu: vec4<f32>;
// The effects reflected directly, nearest first: centre (world), half
// width; half height, frame. Their animations' frames.
struct WaterFx { q: array<vec4<f32>, 4>, e: array<vec4<f32>, 4> };
@group(3) @binding(9) var<uniform> wfx: WaterFx;
@group(3) @binding(10) var fx_frames0: texture_2d_array<f32>;
@group(3) @binding(11) var fx_frames1: texture_2d_array<f32>;
@group(3) @binding(12) var fx_frames2: texture_2d_array<f32>;
@group(3) @binding(13) var fx_frames3: texture_2d_array<f32>;
@group(3) @binding(14) var fx_samp: sampler;

struct WaterO {
    @builtin(position) pos: vec4<f32>,
    @location(0) wp: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) n: vec3<f32>,
    @location(3) crest: f32,
    @location(4) shore: f32,
    @location(5) rest_y: f32,
    @location(6) local: vec3<f32>,
    @location(7) sky_uv: vec2<f32>,
    @location(8) spread: f32,
    @location(9) flow: vec2<f32>,
    @location(10) @interpolate(flat) w: u32,
    @location(11) @interpolate(flat) walls: u32,
};

const W_PI: f32 = 3.14159265358979;
fn w_panorama_uv(dir: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(atan2(dir.x, -dir.z) / (2.0 * W_PI) + 0.5,
                     0.5 - asin(clamp(dir.y, -1.0, 1.0)) / W_PI);
}
fn w_back() -> vec3<f32> { return cross(u.right.xyz, u.up.xyz); }
// A world point or direction in the view's axes (`view * p`).
fn w_view_point(p: vec3<f32>) -> vec3<f32> {
    let d = p - u.cam.xyz;
    return vec3<f32>(dot(u.right.xyz, d), dot(u.up.xyz, d), dot(w_back(), d));
}
fn w_view_dir(v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(u.right.xyz, v), dot(u.up.xyz, v), dot(w_back(), v));
}
// The projection, read back from `u.vp`: x and y scales, and the depth
// row's (z scale, offset) of view-space z.
fn w_proj() -> vec4<f32> {
    let sx = length(vec3<f32>(u.vp[0][0], u.vp[1][0], u.vp[2][0]));
    let sy = length(vec3<f32>(u.vp[0][1], u.vp[1][1], u.vp[2][1]));
    let row2 = vec4<f32>(u.vp[0][2], u.vp[1][2], u.vp[2][2], u.vp[3][2]);
    let a = dot(row2.xyz, w_back());
    return vec4<f32>(sx, sy, a, row2.w);
}
// The depth row's x and y scales: a mirror's or a portal's view, cut at the
// glass; 0 for any other.
fn w_cut() -> vec2<f32> {
    let row2 = vec3<f32>(u.vp[0][2], u.vp[1][2], u.vp[2][2]);
    let c = vec2<f32>(dot(row2, u.right.xyz), dot(row2, u.up.xyz));
    return select(vec2<f32>(0.0), c, abs(c.x) + abs(c.y) > 1e-5 * length(row2));
}
// `projection * vec4(v, w)`.
fn w_clip(v: vec3<f32>, w: f32) -> vec4<f32> {
    let p = w_proj();
    return vec4<f32>(p.x * v.x, p.y * v.y, dot(w_cut(), v.xy) + p.z * v.z + p.w * w, -v.z);
}
// A clip position's place in the frame copy (rows run down).
fn w_uv(c: vec4<f32>) -> vec2<f32> {
    return vec2<f32>(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5);
}
// `viewPosFromDepth`.
fn w_view_from_depth(uv: vec2<f32>, d: f32) -> vec3<f32> {
    let p = w_proj();
    let ray = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0) / p.xy;
    var z = -p.w / (d + p.z - dot(w_cut(), ray));
    // Beyond a cut view's far plane.
    if (z >= 0.0) { z = -u.right.w; }
    return vec3<f32>((uv.x * 2.0 - 1.0) * -z / p.x, (1.0 - uv.y * 2.0) * -z / p.y, z);
}
fn w_depth(uv: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(frame_depth));
    let q = clamp(vec2<i32>(uv * vec2<f32>(size)), vec2<i32>(0), size - 1);
    return textureLoad(frame_depth, q, 0);
}

// One Gerstner wave (`addWave`).
struct Wave { dy: f32, dxz: vec2<f32>, n: vec3<f32> };
fn add_wave(w: Wave, dir: vec2<f32>, wavelength: f32, amp: f32, speed: f32, p: vec2<f32>) -> Wave {
    var o = w;
    let k = 6.2831853 / wavelength;
    let f = k * dot(dir, p) + speed * u.fog_col.w;
    let s = sin(f);
    let c = cos(f);
    let steep = min(0.8 / (k * max(amp, 0.0001) * 4.0), 1.2);
    o.dy += amp * s;
    o.dxz += steep * amp * c * dir;
    o.n.x -= dir.x * k * amp * c;
    o.n.z -= dir.y * k * amp * c;
    o.n.y -= steep * k * amp * s * 0.25;
    return o;
}

@vertex fn water_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) wi: u32,
                    @location(0) a_pos: vec3<f32>, @location(1) a_n: vec3<f32>, @location(2) a_uv: vec2<f32>) -> WaterO {
    let b = waters[wi];
    let size = b.s.xyz;
    var world = b.c.xyz + a_pos * size;
    var o: WaterO;
    let stitched = b.e.y == 1.0;
    if (stitched) { world = a_pos; }
    o.rest_y = world.y;
    let side = vec4<f32>((a_pos.x + 0.5) * size.x, (0.5 - a_pos.x) * size.x,
                         (a_pos.z + 0.5) * size.z, (0.5 - a_pos.z) * size.z);
    var edge = min(min(side.x, side.y), min(side.z, side.w));
    let fade_w = clamp(min(size.x, size.z) * 0.25, 4.0, 48.0);
    var edge_fade = smoothstep(0.0, fade_w, edge);
    var amp_here = b.c.w;
    var spread = b.s.w;
    var flow = b.q.zw * u.fog_col.w;
    if (stitched) {
        // Its body's surface here (`water_joins::Stitched`): how far the
        // shore is, the wave height, spacing and shore fade, the flow.
        edge = a_n.x;
        amp_here = a_n.y;
        spread = floor(a_n.z) / 4095.0;
        edge_fade = fract(a_n.z) * 2.0;
        flow = a_uv * u.fog_col.w;
    }
    o.spread = spread;
    o.flow = flow;
    let top_vert = select(step(0.49, a_pos.y), 1.0, stitched);
    let amp = amp_here * edge_fade * top_vert;
    var wv = Wave(0.0, vec2<f32>(0.0), vec3<f32>(0.0, 1.0, 0.0));
    if (amp > 0.001) {
        let longer = mix(1.0, 2.2, clamp(spread, 0.0, 1.0));
        let slower = inverseSqrt(longer);
        let p = world.xz - flow;
        wv = add_wave(wv, vec2<f32>(0.788, 0.616), 190.0 * longer, amp * 0.42, 1.05 * slower, p);
        wv = add_wave(wv, vec2<f32>(-0.552, 0.834), 118.0 * longer, amp * 0.28, 1.45 * slower, p);
        wv = add_wave(wv, vec2<f32>(0.943, -0.333), 74.0 * longer, amp * 0.19, 1.95 * slower, p);
        wv = add_wave(wv, vec2<f32>(-0.673, -0.740), 38.0 * longer, amp * 0.11, 2.70 * slower, p);
        world.y += wv.dy;
        let dxz = wv.dxz * 0.75 * edge_fade;
        world.x += dxz.x;
        world.z += dxz.y;
    }
    // normalMatrix of translate * scale: the normal over the size.
    let base_n = select(normalize(a_n / size), vec3<f32>(0.0, 1.0, 0.0), stitched);
    let top_face = select(top_vert * step(0.5, base_n.y), 1.0, stitched);
    o.n = normalize(mix(base_n, normalize(wv.n), top_face));
    o.wp = world;
    o.uv = select(a_uv, (a_pos.xz - b.f.xy) / b.f.zw, stitched);
    o.crest = clamp(wv.dy / max(amp_here * 0.85, 0.001) * 0.5 + 0.5, 0.0, 1.0);
    o.shore = edge;
    o.local = select(a_pos, vec3<f32>((a_pos.xz - b.c.xz) / size.xz, 0.5).xzy, stitched);
    o.sky_uv = vec2<f32>(0.0);
    if (wu.y > 0.5) {
        let reflected = reflect(normalize(world - u.cam.xyz), o.n);
        let forward = cross(u.up.xyz, u.right.xyz);
        let uv = w_panorama_uv(reflected);
        let heading = w_panorama_uv(forward).x;
        var relative = uv.x - heading;
        relative -= floor(relative + 0.5);
        o.sky_uv = vec2<f32>(heading + relative, uv.y);
    }
    o.pos = clip_of(world);
    o.w = wi;
    o.walls = select(0u, 1u, (b.e.y == 0.0 && vi < 36u) || b.e.y == 2.0);
    return o;
}

const SUN_DIR: vec3<f32> = vec3<f32>(0.4767, 0.6555, 0.5859);
const SUN_COLOR: vec3<f32> = vec3<f32>(1.00, 0.95, 0.82);
fn hash21(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453123);
}
fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}
fn w_tone(x: vec3<f32>) -> vec3<f32> {
    return clamp(x * (1.0 + x / 16.0) / (1.0 + x), vec3<f32>(0.0), vec3<f32>(1.0));
}
// The frame copy at `uv`; in Advanced, as the display colour it will be.
fn w_scene(uv: vec2<f32>, hd: bool) -> vec3<f32> {
    let c = textureSampleLevel(frame_colour, frame_samp, uv, 0.0).rgb;
    if (hd) {
        return pow(w_tone(max(c, vec3<f32>(0.0)) * u.hd.x), vec3<f32>(1.0 / 2.2));
    }
    return c;
}
fn reflection_fade(v: vec3<f32>) -> f32 {
    return 1.0 - smoothstep(1024.0, 1536.0, length(v));
}
// `marchReflection` / `traceReflection`: the scene colour the reflected
// ray meets on screen (rgb) and a confidence (a).
fn trace_reflection(origin: vec3<f32>, dir: vec3<f32>, hd: bool) -> vec4<f32> {
    let clip_origin = w_clip(origin, 1.0);
    let clip_dir = w_clip(dir, 0.0);
    var stride = max(2.0, -origin.z * 0.02);
    var s = 0.0;
    var prev = 0.0;
    for (var i = 0; i < 10; i++) {
        prev = s;
        s += stride;
        stride *= 1.22;
        let pz = origin.z + dir.z * s;
        if (pz > -0.5) { break; }
        let c = clip_origin + clip_dir * s;
        let uv = w_uv(c);
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) { break; }
        let d = w_depth(uv);
        if (d >= 0.99999) { continue; }
        let scene_z = w_view_from_depth(uv, d).z;
        let gap = scene_z - pz;
        let thickness = clamp(stride * 1.5, 2.0, 48.0);
        if (gap > 0.0 && gap < thickness) {
            var lo = prev;
            var hi = s;
            for (var j = 0; j < 5; j++) {
                let mid = (lo + hi) * 0.5;
                let muv = w_uv(clip_origin + clip_dir * mid);
                let mz = w_view_from_depth(muv, w_depth(muv)).z;
                if (mz > origin.z + dir.z * mid) { hi = mid; } else { lo = mid; }
            }
            let huv = w_uv(clip_origin + clip_dir * hi);
            let hz = w_view_from_depth(huv, w_depth(huv)).z;
            if (hz - (origin.z + dir.z * hi) > thickness) { return vec4<f32>(0.0); }
            let edge = smoothstep(vec2<f32>(0.0), vec2<f32>(0.08), huv)
                     * smoothstep(vec2<f32>(0.0), vec2<f32>(0.08), vec2<f32>(1.0) - huv);
            let fade = edge.x * edge.y * (1.0 - smoothstep(7.0, 10.0, f32(i)));
            return vec4<f32>(w_scene(huv, hd), fade);
        }
    }
    return vec4<f32>(0.0);
}
// How opaque effect `k`'s current frame is at `uv` (on its quad).
fn fx_alpha(k: i32, uv: vec2<f32>, frame: i32) -> f32 {
    // (Ends in a return, with no fires too: Direct3D's compiler asks for it.)
    var a = 0.0;
//#fires
    switch k {
        case 0: { a = textureSampleLevel(fx_frames0, fx_samp, uv, frame, 0.0).a; }
        case 1: { a = textureSampleLevel(fx_frames1, fx_samp, uv, frame, 0.0).a; }
        case 2: { a = textureSampleLevel(fx_frames2, fx_samp, uv, frame, 0.0).a; }
        default: { a = textureSampleLevel(fx_frames3, fx_samp, uv, frame, 0.0).a; }
    }
//#/fires
    return a;
}
// `reflectEffects`: an effect is a flat, camera-facing quad the ray march
// steps through or past; it is reflected directly. Where the reflected ray
// passes the effect's centre, its offset from the centre says which texel
// of the quad it meets; that texel is on screen, in the frame copy. It is
// reflected where the animation's frame is at least half opaque there and
// nothing opaque stands in front of it. (Python writes the effects' solid
// texels into the depth buffer and tests that; here nothing draws depth
// after the opaque stage, so the frame's own alpha is read instead: the
// same texels.) The colour (rgb) and a confidence (a).
fn reflect_effects(p: vec3<f32>, r: vec3<f32>, hd: bool) -> vec4<f32> {
    var up_across = vec3<f32>(0.0, 1.0, 0.0) - r * r.y;
    let up_length = length(up_across);
    if (up_length < 0.001) { return vec4<f32>(0.0); }
    up_across /= up_length;
    var right_across = cross(up_across, r);
    if (dot(right_across, u.right.xyz) < 0.0) { right_across = -right_across; }
    let count = i32(wu.w);
    for (var k = 0; k < 4; k++) {
        if (k >= count) { break; }
        let centre = wfx.q[k].xyz;
        let half_width = wfx.q[k].w;
        let half_height = wfx.e[k].x;
        let along = dot(centre - p, r);
        if (along <= 0.0) { continue; }
        let offset = p + r * along - centre;
        let ox = dot(offset, right_across);
        let oy = dot(offset, up_across);
        if (abs(ox) >= half_width || abs(oy) >= half_height) { continue; }
        let texel = w_view_point(centre + u.right.xyz * ox + u.up.xyz * oy);
        if (texel.z > -0.5) { continue; }
        let uv = w_uv(w_clip(texel, 1.0));
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) { continue; }
        let quad_uv = vec2<f32>(ox / half_width * 0.5 + 0.5, 0.5 - oy / half_height * 0.5);
        if (fx_alpha(k, quad_uv, i32(wfx.e[k].y)) < 0.5) { continue; }
        let d = w_depth(uv);
        let tolerance = 2.0 + abs(texel.z) * 0.004;
        if (d < 0.99999 && w_view_from_depth(uv, d).z > texel.z + tolerance) { continue; }
        let edge = smoothstep(vec2<f32>(0.0), vec2<f32>(0.04), uv)
                 * smoothstep(vec2<f32>(0.0), vec2<f32>(0.04), vec2<f32>(1.0) - uv);
        return vec4<f32>(w_scene(uv, hd), edge.x * edge.y);
    }
    return vec4<f32>(0.0);
}
fn sky_color(dir: vec3<f32>, sky_uv: vec2<f32>, ripple: vec2<f32>) -> vec3<f32> {
    if (wu.y > 0.5) {
        return textureSampleLevel(sky_pano, sky_samp, sky_uv + ripple * 0.03, 0.0).rgb;
    }
    let h = clamp(dir.y, 0.0, 1.0);
    var sky = mix(vec3<f32>(0.66, 0.76, 0.83), vec3<f32>(0.19, 0.38, 0.66), pow(h, 0.55));
    let sun = max(dot(dir, SUN_DIR), 0.0);
    sky += SUN_COLOR * (pow(sun, 350.0) * 3.0 + pow(sun, 24.0) * 0.18);
    return sky;
}

// `water.frag`; GL's window y runs up, wgpu's down: screen-space offsets'
// y is turned over.
// Plain water's: how much of the frame behind shows through what it covers.
var<private> w_through: f32 = 0.0;
fn water_colour(i: WaterO, hd: bool) -> vec4<f32> {
    let b = waters[i.w];
    let size = b.s.xyz;
    let tint = b.t.rgb;
    let emissive = b.t.w;
    let opacity = b.p.x;
    let reflectivity = b.p.y;
    let fresnel_intensity = b.p.y;
    let distortion = b.p.z;
    let refraction = b.p.w;
    let roughness = b.q.x;
    let time = u.fog_col.w;
    let local_eye = (u.cam.xyz - b.c.xyz) / size;
    let skip_sides = i.walls == 1u && b.q.y > 0.5;
    // Taken here, in uniform control flow, for every fragment.
    let ray = i.local - local_eye;
    let top = local_eye.xz + ray.xz * ((0.5 - local_eye.y) / min(ray.y, -1.0e-6));
    let top_per_pixel = fwidth(top);
    let flow_pos = i.wp.xz - i.flow;
    let view_dist = length(u.cam.xyz - i.wp);
    var geo_n = normalize(i.n);
    let top_surface = abs(geo_n.y) > 0.5;
    let view_dir = (u.cam.xyz - i.wp) / max(view_dist, 0.0001);
    let backside = select(dot(geo_n, view_dir) < 0.0, u.cam.y < i.rest_y, top_surface);
    if (backside) { geo_n = -geo_n; }
    let top_face = step(0.35, abs(geo_n.y));
    var wuv: vec2<f32>;
    if (top_face > 0.5) {
        wuv = flow_pos;
    } else if (abs(geo_n.x) > abs(geo_n.z)) {
        wuv = vec2<f32>(flow_pos.y, i.wp.y - time * 6.0);
    } else {
        wuv = vec2<f32>(flow_pos.x, i.wp.y - time * 6.0);
    }
    let ruv = wuv * mix(1.0, 0.59, clamp(i.spread, 0.0, 1.0));
    // (A texel for a picture: no ripples, `Knob::Ripples`.)
    let rippled = textureDimensions(normal_map).x > 1u;
    var ripple = vec2<f32>(0.0);
    if (rippled) {
        let r1 = textureSample(normal_map, normal_samp, ruv * 0.0110 + time * vec2<f32>(0.021, 0.014)).xy - 0.5;
        let r2 = textureSample(normal_map, normal_samp, ruv * 0.0047 + time * vec2<f32>(-0.011, 0.008)).xy - 0.5;
        let r3 = textureSample(normal_map, normal_samp, ruv * 0.0310 + time * vec2<f32>(0.016, -0.029)).xy - 0.5;
        ripple = r1 + r2 * 0.65 + r3 * 0.35;
    }
    // A wall fragment the top surface covers: written fully transparent
    // (the derivatives below are still taken by every fragment).
    var covered = false;
    if (skip_sides) {
        let two_pixels = 2.0 * max(top_per_pixel.x, top_per_pixel.y);
        let inset = 0.5 - two_pixels;
        var t_enter = 0.0;
        if (abs(local_eye.x) > 0.5 && abs(ray.x) > 1.0e-6) {
            t_enter = max(t_enter, (sign(local_eye.x) * 0.5 - local_eye.x) / ray.x);
        }
        if (abs(local_eye.z) > 0.5 && abs(ray.z) > 1.0e-6) {
            t_enter = max(t_enter, (sign(local_eye.z) * 0.5 - local_eye.z) / ray.z);
        }
        let margin = b.c.w / max(size.y, 1.0e-6);
        let before = i.local.y - ray.y * two_pixels / max(length(ray.xz), 1.0e-6);
        let world_ray = ray * size;
        let steep = -world_ray.y > 0.2 * length(world_ray.xz);
        if (steep && local_eye.y + t_enter * ray.y > 0.5 + margin
                && before < 0.5 - margin
                && abs(top.x) < inset && abs(top.y) < inset) {
            covered = true;
        }
    }
    if (rippled) {
        var broad = vec2<f32>(
            vnoise(flow_pos * 0.006 + vec2<f32>(time * 0.004, -time * 0.003)),
            vnoise(flow_pos * 0.008 + vec2<f32>(-time * 0.003, time * 0.005))) - 0.5;
        broad += (vec2<f32>(
            vnoise(flow_pos * 0.0037 + vec2<f32>(-time * 0.002, time * 0.001)),
            vnoise(flow_pos * 0.0051 + vec2<f32>(time * 0.001, time * 0.002))) - 0.5) * 0.55;
        ripple += broad * 0.55;
    }
    let detail_fade = 1.0 / (1.0 + view_dist * 0.0009);
    let ripple_strength = (0.34 + i.crest * 0.18) * detail_fade;
    var n: vec3<f32>;
    if (top_face > 0.5) {
        n = normalize(vec3<f32>(geo_n.x + ripple.x * ripple_strength, geo_n.y, geo_n.z + ripple.y * ripple_strength));
    } else {
        let up = vec3<f32>(0.0, 1.0, 0.0);
        let tangent = normalize(cross(up, geo_n));
        n = normalize(geo_n + (tangent * ripple.x + up * ripple.y) * ripple_strength * 0.6);
    }
    // Refraction (as the glass's, by the rippled normal).
    let ior = max(refraction, 1.0);
    let eta = select(1.0 / ior, ior, backside);
    let straight = -view_dir;
    var refract_dir = refract(straight, n, eta);
    var total_internal = 0.0;
    if (dot(refract_dir, refract_dir) < 0.25) {
        refract_dir = straight;
        total_internal = 1.0;
    }
    var delta = w_view_dir(refract_dir - straight);
    let delta_len = length(delta);
    if (delta_len > 1.0e-5) { delta = delta / delta_len; } else { delta = vec3<f32>(0.0); }
    let proj = w_proj();
    let normal_view = normalize(w_view_dir(n)).xy;
    let grazing = 1.0 - clamp(abs(dot(view_dir, n)), 0.0, 1.0);
    let refraction_warp = delta.xy * proj.xy * (0.055 + 0.035 * grazing);
    let normal_warp = normal_view * (0.012 + 0.010 * grazing);
    let warp1 = vnoise(i.wp.xz * 0.08 + i.uv * 3.0);
    let warp2 = vnoise(i.wp.xy * 0.11 + i.uv * 5.0);
    let micro_warp = (vec2<f32>(warp1, warp2) - 0.5) * 0.020;
    let screen = vec2<f32>(textureDimensions(frame_colour));
    let screen_uv = i.pos.xy / max(screen, vec2<f32>(1.0));
    let offset = (refraction_warp + normal_warp + micro_warp) * distortion;
    var refract_uv = clamp(screen_uv + vec2<f32>(offset.x, -offset.y), vec2<f32>(0.001), vec2<f32>(0.999));
    let have_depth = b.q.y > 0.5 && !backside;
    let surface_view = w_view_point(i.wp);
    var thickness = 1.0e4;
    var bed_depth = 1.0e4;
    var bed_world = i.wp - vec3<f32>(0.0, 1.0e4, 0.0);
    var bed_visible = false;
    if (have_depth) {
        var d_bed = w_depth(refract_uv);
        var bed_view = w_view_from_depth(refract_uv, d_bed);
        if (bed_view.z > surface_view.z) {
            refract_uv = clamp(screen_uv, vec2<f32>(0.001), vec2<f32>(0.999));
            d_bed = w_depth(refract_uv);
            bed_view = w_view_from_depth(refract_uv, d_bed);
        }
        if (d_bed < 0.99999) {
            thickness = max(length(bed_view) - length(surface_view), 0.0);
            bed_world = u.cam.xyz - view_dir * length(bed_view);
            bed_depth = max(i.wp.y - bed_world.y, 0.0);
            bed_visible = true;
        }
    }
    // Plain (`wu.x`): no copy of the frame. What it would add is left to the
    // blending: as much of the frame as `through` says shows by itself.
    var transmitted = vec3<f32>(0.0);
    if (wu.x < 0.5) { transmitted = w_scene(refract_uv, hd); }
    if (roughness > 0.001 && wu.x < 0.5) {
        let blur = roughness * 4.0 / max(screen, vec2<f32>(1.0));
        transmitted += w_scene(clamp(refract_uv + vec2<f32>(blur.x, 0.0), vec2<f32>(0.001), vec2<f32>(0.999)), hd);
        transmitted += w_scene(clamp(refract_uv - vec2<f32>(blur.x, 0.0), vec2<f32>(0.001), vec2<f32>(0.999)), hd);
        transmitted += w_scene(clamp(refract_uv - vec2<f32>(0.0, blur.y), vec2<f32>(0.001), vec2<f32>(0.999)), hd);
        transmitted = transmitted / 4.0;
    }
    let ndv = max(dot(n, view_dir), 0.0);
    let deep = tint * 0.55;
    let shallow = tint * 1.25 + vec3<f32>(0.02, 0.10, 0.09);
    var body = mix(deep, shallow, pow(1.0 - ndv, 1.5) * 0.7 + 0.15);
    let sss = pow(i.crest, 2.0) * pow(max(dot(view_dir, -normalize(vec3<f32>(SUN_DIR.x, 0.0, SUN_DIR.z))), 0.0), 2.0);
    body += (tint * 0.8 + vec3<f32>(0.05, 0.22, 0.18)) * sss;
    body *= 0.45 + 0.55 * max(dot(n, SUN_DIR), 0.0);
    var transmission: vec3<f32>;
    // Caustics: sampled with explicit gradients (the bed's place is not
    // uniform across a quad); the same texels as GL's implicit ones.
    let cuv = (bed_world.xz - i.flow) * 0.03;
    let c1 = textureSampleGrad(normal_map, normal_samp, cuv + time * vec2<f32>(0.031, 0.022), dpdx(cuv), dpdy(cuv)).x;
    let c2 = textureSampleGrad(normal_map, normal_samp, cuv * 1.37 - time * vec2<f32>(0.024, 0.037), dpdx(cuv) * 1.37, dpdy(cuv) * 1.37).y;
    if (have_depth) {
        if (top_face > 0.5 && bed_visible) {
            let caustic = pow(1.0 - abs(c1 + c2 - 1.0), 10.0);
            transmitted *= 1.0 + caustic * 0.55 * exp(-bed_depth * 0.03) * detail_fade;
        }
        let absorb = ((vec3<f32>(1.0) - clamp(tint, vec3<f32>(0.0), vec3<f32>(1.0))) * 0.018 + 0.002)
                   * clamp(opacity, 0.05, 1.0) * 2.0;
        let extinction = exp(-absorb * thickness);
        transmission = transmitted * extinction + body * (vec3<f32>(1.0) - extinction);
    } else {
        transmission = mix(transmitted * mix(vec3<f32>(1.0), tint, 0.35), body, 0.45);
    }
    let f0 = 0.020373;
    var fresnel = f0 + (1.0 - f0) * pow(1.0 - ndv, 5.0);
    fresnel = clamp(fresnel * clamp(fresnel_intensity, 0.0, 4.0), 0.0, 1.0);
    let r = reflect(-view_dir, n);
    var reflection = sky_color(r, i.sky_uv, ripple);
    var scene_reflection = 0.0;
    let ssr_fade = reflection_fade(surface_view);
    if (have_depth && wu.z > 0.5 && top_face > 0.5 && ssr_fade > 0.0) {
        let ssr = trace_reflection(surface_view, normalize(w_view_dir(r)), hd);
        scene_reflection = ssr.a * (1.0 - roughness * 0.6) * ssr_fade;
        reflection = mix(reflection, ssr.rgb, scene_reflection);
        if (wu.w > 0.5) {
            // By the wave's own normal, with only a little of the ripple
            // detail: a small object a few hundred units off, reflected by
            // the full detail normal, scatters into speckle.
            let calm = normalize(mix(geo_n, n, 0.2));
            var effect = reflect_effects(i.wp, reflect(-view_dir, calm), hd);
            effect.a *= ssr_fade;
            if (effect.a > 0.0) {
                reflection = mix(reflection, effect.rgb, effect.a);
                scene_reflection = max(scene_reflection, effect.a);
            }
        }
    }
    var weight = max(fresnel, clamp(reflectivity, 0.0, 1.0) * 0.5);
    weight = max(weight, clamp(reflectivity, 0.0, 1.0) * 0.8 * scene_reflection);
    var colour = mix(transmission, reflection, weight);
    // No lamp lights the water: Python's `water.frag` declares
    // `lights[MAX_LIGHTS]`, which `light_ubo_source` (its pattern wants a
    // number there) leaves a plain uniform array that nothing fills, so
    // every light has radius 0 and its loop adds nothing (checked on the
    // running editor: no `FioLightBlock` in the water program, Classic and
    // HD_High). The sun's highlight below is all the water shows.
    let hs = normalize(SUN_DIR + view_dir);
    var sun_spec = pow(max(dot(n, hs), 0.0), 320.0);
    let sparkle = vnoise(wuv * 0.9 + vec2<f32>(time * 1.7, -time * 1.3))
                * vnoise(wuv * 1.7 - vec2<f32>(time * 0.9, -time * 1.1));
    sun_spec *= (1.0 + sparkle * 6.0) * detail_fade;
    let specular = SUN_COLOR * sun_spec * 2.2;
    var foam = 0.0;
    if (top_face > 0.5) {
        let foam_noise = vnoise(wuv * 0.16 + vec2<f32>(time * 0.05, -time * 0.04)) * 0.6
                       + vnoise(wuv * 0.45 - vec2<f32>(time * 0.07, time * 0.06)) * 0.4;
        let crest_foam = smoothstep(0.68, 0.92, i.crest) * smoothstep(0.35, 0.75, foam_noise);
        let shore_wave = 0.5 + 0.5 * sin(i.shore * 0.30 - time * 1.8);
        var shore_foam = (1.0 - smoothstep(2.0, 26.0, i.shore)) * (0.30 + 0.70 * shore_wave)
                       * smoothstep(0.25, 0.60, foam_noise + 0.15);
        if (have_depth) {
            let contact = 1.0 - smoothstep(0.0, 2.5, bed_depth);
            let lapping = 0.5 + 0.5 * sin(bed_depth * 2.5 - time * 2.2);
            shore_foam = max(shore_foam, contact * (0.35 + 0.65 * lapping) * smoothstep(0.2, 0.55, foam_noise + 0.1));
        }
        foam = clamp(crest_foam + shore_foam, 0.0, 1.0);
    }
    colour += specular * (0.35 + 0.65 * reflectivity);
    colour = mix(colour, vec3<f32>(0.90, 0.95, 0.96), foam * 0.85);
    var alpha = clamp(opacity, 0.05, 1.0) * (0.60 + 0.40 * (1.0 - ndv));
    alpha = clamp(alpha + fresnel * 0.35 + foam * 0.45 + sun_spec * 0.4, 0.05, 1.0);
    if (have_depth && top_face > 0.5) {
        alpha = smoothstep(0.0, 1.5, bed_depth);
    }
    if (backside && total_internal > 0.5) {
        colour = mix(colour, body, 0.85);
    }
    if (backside) {
        colour = mix(colour, tint * 1.4 + vec3<f32>(0.10, 0.18, 0.20), 0.35);
        alpha = min(alpha + 0.15, 1.0);
    }
    if (emissive > 0.0) {
        colour = mix(colour, tint * 1.6 + vec3<f32>(0.04), 0.7 * emissive);
        alpha = min(alpha + 0.3 * emissive, 1.0);
    }
    if (covered || beyond(i.wp)) {
        return vec4<f32>(0.0);
    }
    let fogged = fog_amount(i.wp);
    let shown = mix(colour, u.fog_col.rgb, fogged);
    if (wu.x > 0.5) { w_through = 0.55 * (1.0 - weight) * (1.0 - foam * 0.85) * (1.0 - fogged); }
    return vec4<f32>(shown, alpha);
}
@fragment fn water_fs(i: WaterO) -> @location(0) vec4<f32> {
    let c = water_colour(i, false);
    return vec4<f32>(c.rgb / (1.0 - w_through), c.a * (1.0 - w_through));
}
@fragment fn water_fs_hd(i: WaterO) -> @location(0) vec4<f32> {
    let c = water_colour(i, true);
    if (wu.x > 0.5) { return vec4<f32>(display_to_scene(c.rgb) / (1.0 - w_through), c.a * (1.0 - w_through)); }
    // Python's frame holds encoded colours and blends those; this one holds
    // light. What comes out over the copy is Python's; as much of the light
    // behind as every colour keeps is left to the blending, so that waters
    // seen through one another (which the copy has not) darken it in turn.
    let behind = textureLoad(frame_colour, vec2<i32>(i.pos.xy), 0).rgb;
    let e = vec3<f32>(1.0 / 2.2);
    let mixed = mix(pow(max(behind, vec3<f32>(0.0)), e), pow(display_to_scene(c.rgb), e), c.a);
    let light = pow(mixed, vec3<f32>(2.2));
    let keep = light / max(behind, vec3<f32>(1.0e-5));
    let through = min(1.0 - c.a, min(keep.x, min(keep.y, keep.z)));
    return vec4<f32>(light - behind * through, 1.0 - through);
}
"#;
