//! The terrain pass (`renderer/core/terrain_gl.py`; Advanced's
//! `_TERRAIN_MAIN`): the ground's chunks, welded neighbours' looks blended
//! into them, the strata walls at the terrain's edge and the grass.
//!
//! The data is `fio_app::terrain` (what is there) and
//! `fio_sim::terrain::table` (what is built). Everything built has an id
//! never used again: the pass uploads the ids it has not seen, frees those
//! that went, and an unchanged terrain uploads nothing, whether the editor
//! or Play draws it.
//!
//! * A chunk of heightfield is its bordered height grid, in one storage
//!   buffer for all of them ([`Heights`]); the vertex shader makes its
//!   vertices, drawn indexed (one index buffer a detail level).
//! * A Blocks chunk is its own vertex buffer.
//! * Per chunk drawn, weld pass and wall a small instance record ([`Rec`]);
//!   per terrain its look ([`Look`]), read by index.
//! * Grass is a buffer of blades a chunk.
//! * The painted tiles are layers of one array.
//!
//! What is in view is found on the CPU for each view drawn (the 3D view, a
//! portal's), by `TerrainTable.visible`'s box, nearest first.
//!
//! Classic draws at [`Stage::Opaque`]; Advanced in the world's own pass
//! ([`ScenePass::draw_surfaces`]), with the surfaces' data, so that water,
//! occlusion and reflections see the ground as any other surface.

use fio_app::drawn::Draw as _;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use fio_app::brush_shapes::Display;
use fio_sim::terrain::frame::Frame;
use fio_sim::terrain::grass::{Blade, MAX_DISTANCE};
use fio_sim::terrain::look::{effective_layers, MAX_PALETTE, TILING_SCALE};
use fio_sim::terrain::mesh::{grid_indices, BlockVertex};
use fio_sim::terrain::paint::{Tile, MIP_LEVELS, SIDE};
use fio_sim::terrain::table::{visible, Source};
use fio_sim::terrain::TerraceMode;
use fio_sim::terrain::{Terrain as Land, TerrainSet};

use super::{Both, Build, ScenePass, Stage, Sync, View};

/// `TERRAIN_WELD_MAX`, `TERRAIN_WELD_WAVES`, `TERRAIN_HOLES_MAX`.
const WELD_MAX: usize = 8;
const WELD_WAVES: usize = 3;
const HOLES_MAX: usize = 16;
/// Chunks nearer than this draw whole blades (`GRASS_LOD_DISTANCE`), and
/// their vertices; farther ones draw a triangle each.
const GRASS_NEAR: f64 = 700.0;
const GRASS_VERTICES: [u32; 2] = [27, 3];

/// `TLook` in the shader.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Look {
    range: [f32; 4],
    layers: [f32; 4],
    slope: [f32; 4],
    cell: [f32; 4],
    wall: [f32; 4],
    speckle: [f32; 4],
    blotch: [f32; 4],
    misc: [f32; 4],
    flags: [u32; 4],
    flags2: [u32; 4],
    flags3: [u32; 4],
    skirt: [f32; 4],
    edge: [f32; 4],
    soil: [f32; 4],
    blocks: [f32; 4],
    grass: [f32; 4],
    grass_tip: [f32; 4],
    palette: [[f32; 4]; MAX_PALETTE],
    grad_c: [[f32; 4]; 32],
    grad_d: [[f32; 4]; 32],
    holes: [[f32; 4]; HOLES_MAX],
    weld_rect: [[f32; 4]; WELD_MAX],
    weld_hole: [[f32; 4]; WELD_MAX],
    own_hole: [[f32; 4]; WELD_MAX],
    waves: [[[f32; 4]; WELD_WAVES]; WELD_MAX],
}

fn row(r: [f64; 4]) -> [f32; 4] {
    r.map(|v| v as f32)
}
fn rgb(c: [f64; 3], w: f64) -> [f32; 4] {
    row([c[0], c[1], c[2], w])
}

/// `shader_uniforms` and the rest of a terrain's frame.
fn look(t: &Land, f: &Frame) -> Look {
    let l = &t.look;
    let a = &l.appearance;
    let scale = t.mesh_scale.max(1e-6);
    let [lo, hi] = f.range;
    let hi = if hi - lo < 1e-3 { lo + 1.0 } else { hi };
    let [h0, h1, h2] = effective_layers(l.layers);
    let g = l.gradient_rows();
    let mut palette = [[0.0; 4]; MAX_PALETTE];
    for (p, c) in palette.iter_mut().zip(&a.palette) {
        *p = rgb(*c, 0.0);
    }
    let mut holes = [[0.0; 4]; HOLES_MAX];
    for (o, h) in holes.iter_mut().zip(t.holes()) {
        *o = row(*h);
    }
    let mut out = Look {
        range: row([lo, hi, TILING_SCALE, f64::from(u8::from(a.smooth_shading))]),
        layers: row([h0, h1, h2, a.layer_blend]),
        slope: row([a.slope_rock, a.contour_lines, a.contour_width, a.grid_lines]),
        cell: row([
            a.grid_size * scale,
            t.offset_x,
            t.offset_z,
            a.cell_variation,
        ]),
        wall: rgb(a.wall_color, a.wall_amount),
        speckle: rgb(a.speckle_color, a.speckle_amount),
        blotch: rgb(a.patch_color, a.patch_amount),
        misc: row([a.wall_stripes, a.band_height * scale, f.hole_inset, 0.0]),
        flags: [
            a.color_mode as u32,
            a.palette.len().min(MAX_PALETTE) as u32,
            l.textures_active().into(),
            g.count,
        ],
        flags2: [
            a.light_steps.max(0) as u32,
            a.dither_levels.max(0) as u32,
            a.fixed_lighting.into(),
            l.flat_mode.into(),
        ],
        // Welded, every blade carries its own colour.
        flags3: [
            t.holes().len().min(HOLES_MAX) as u32,
            (!l.grass.color_custom || f.welded).into(),
            l.grass.tip_color.is_none().into(),
            0,
        ],
        skirt: [0.0; 4],
        edge: row(t.rect()),
        soil: row([0.0, 0.0, l.grass.height, 0.0]),
        blocks: if t.shape.mode == TerraceMode::Blocks {
            let cell = t.block_cell();
            row([
                cell,
                t.terrace_step(),
                t.offset_x.rem_euclid(cell),
                t.offset_z.rem_euclid(cell),
            ])
        } else {
            [0.0; 4]
        },
        grass: rgb(l.grass.color, 0.0),
        grass_tip: rgb(l.grass_tip(), 0.0),
        palette,
        grad_c: g.color,
        grad_d: g.delta,
        holes,
        weld_rect: [[0.0; 4]; WELD_MAX],
        weld_hole: [[0.0; 4]; WELD_MAX],
        own_hole: [[0.0; 4]; WELD_MAX],
        waves: [[[0.0; 4]; WELD_WAVES]; WELD_MAX],
    };
    if let Some(s) = &f.skirt {
        out.skirt = row([s.floor, s.basement, s.meta, s.band]);
        out.soil[0] = s.soil as f32;
        out.soil[1] = s.lean as f32;
    }
    if let Some(w) = &f.weld {
        out.misc[3] = w.band as f32;
        out.weld_rect[0] = row(t.rect());
        out.waves[0] = w.waves.map(row);
        for (i, n) in w.looks.iter().take(WELD_MAX - 1).enumerate() {
            out.weld_rect[i + 1] = row(n.rect);
            out.weld_hole[i + 1] = n.hole.map_or([0.0; 4], row);
            out.own_hole[i + 1] = n.own_hole.map_or([0.0; 4], row);
            out.waves[i + 1] = n.waves.map(row);
        }
    }
    out
}

/// `Rec` in the shader: a chunk drawn, one of its weld passes, or a wall.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Rec {
    /// x, z, grid step, and the height its biome colours start from.
    at: [f32; 4],
    /// The range of heights they span.
    more: [f32; 4],
    /// Resolution, first height, its terrain's look, the look drawn.
    c: [u32; 4],
    /// Paint layer + 1, weld pass, side, [`side_step`] of each side (a byte
    /// each).
    d: [u32; 4],
}
/// Of a chunk's `res` quads along a side, how many lie between the points it
/// shares with a neighbour of `next` quads (0: none there).
fn side_step(res: u32, next: u32) -> u32 {
    let (mut a, mut b) = (res, next);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    res / a.max(1)
}

const REC_ATTRS: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![8 => Float32x4, 9 => Float32x4, 10 => Uint32x4, 11 => Uint32x4];
const BLOCK_ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x2, 4 => Float32x3];
const BLADE_ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32, 3 => Float32, 4 => Float32x3];

/// The height grids, end to end in one buffer: a freed place is taken by
/// the next grid of the same detail.
struct Heights {
    buf: wgpu::Buffer,
    used: u32,
    free: HashMap<u32, Vec<u32>>,
    /// Grid id -> where it starts, its detail.
    held: HashMap<u64, (u32, u32)>,
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

impl Heights {
    /// A place for a grid of `n` heights; whether the buffer was replaced.
    fn place(&mut self, s: &Sync<'_>, id: u64, res: u32, n: u32) -> (u32, bool) {
        if let Some(at) = self.free.get_mut(&res).and_then(Vec::pop) {
            self.held.insert(id, (at, res));
            return (at, false);
        }
        let at = self.used;
        self.used += n;
        let need = u64::from(self.used) * 4;
        let grown = need > self.buf.size();
        if grown {
            let new = buffer(
                s.device,
                "terrain heights",
                need.next_power_of_two(),
                wgpu::BufferUsages::STORAGE,
            );
            let mut enc = s.device.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(&self.buf, 0, &new, 0, self.buf.size());
            s.queue.submit([enc.finish()]);
            self.buf = new;
        }
        self.held.insert(id, (at, res));
        (at, grown)
    }
}

/// The painted tiles, a layer each.
struct Paints {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    layers: u32,
    free: Vec<u32>,
    /// By the tile's address, which it is held to keep.
    held: HashMap<usize, (Arc<Tile>, u32)>,
}

fn paint_array(device: &wgpu::Device, layers: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain paint"),
        size: wgpu::Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
            depth_or_array_layers: layers,
        },
        mip_level_count: MIP_LEVELS as u32 + 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (tex, view)
}

impl Paints {
    /// Keep the layers of `live`, upload the tiles without one. Tiles past
    /// the device's layer limit stay undrawn. Whether the array was replaced.
    fn sync(&mut self, s: &mut Sync<'_>, live: &[&Arc<Tile>]) -> bool {
        let keep: HashSet<usize> = live.iter().map(|t| Arc::as_ptr(t) as usize).collect();
        let free = &mut self.free;
        self.held.retain(|k, (_, layer)| {
            keep.contains(k) || {
                free.push(*layer);
                false
            }
        });
        let limit = s.device.limits().max_texture_array_layers;
        let want = (keep.len() as u32).min(limit);
        let mut replaced = false;
        if want > self.layers {
            let layers = want.next_power_of_two().min(limit);
            let (tex, view) = paint_array(s.device, layers);
            if !self.held.is_empty() {
                let mut enc = s.device.create_command_encoder(&Default::default());
                for mip in 0..=MIP_LEVELS as u32 {
                    let side = SIDE as u32 >> mip;
                    let at = |texture| wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: mip,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    };
                    enc.copy_texture_to_texture(
                        at(&self.tex),
                        at(&tex),
                        wgpu::Extent3d {
                            width: side,
                            height: side,
                            depth_or_array_layers: self.layers,
                        },
                    );
                }
                s.queue.submit([enc.finish()]);
            }
            self.free.extend(self.layers..layers);
            (self.tex, self.view, self.layers) = (tex, view, layers);
            replaced = true;
        }
        for tile in live {
            let key = Arc::as_ptr(tile) as usize;
            if self.held.contains_key(&key) {
                continue;
            }
            let Some(layer) = self.free.pop() else { break };
            let mut from = 0;
            for mip in 0..=MIP_LEVELS as u32 {
                let side = SIDE as u32 >> mip;
                let bytes = (side * side * 4) as usize;
                s.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &tile.rgba[from..from + bytes],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(side * 4),
                        rows_per_image: Some(side),
                    },
                    wgpu::Extent3d {
                        width: side,
                        height: side,
                        depth_or_array_layers: 1,
                    },
                );
                from += bytes;
            }
            s.uploaded += from;
            self.held.insert(key, ((*tile).clone(), layer));
        }
        replaced
    }
}

/// One chunk as drawn.
struct Item {
    /// Its terrain: the order they are drawn in.
    terrain: usize,
    origin: [f64; 2],
    size: f64,
    y: [f64; 2],
    /// Drawn as lines ([`Style::Lines`]).
    lines: bool,
    /// A Blocks chunk's vertices; else the heightfield's detail.
    blocks: Option<(wgpu::Buffer, u32)>,
    /// How many of them, the last, are walls of strata.
    cliffs: u32,
    res: u32,
    /// Its record; its weld passes' follow, then its walls'.
    rec: u32,
    welds: u32,
    walls: u32,
    /// The box its walls stand in.
    wall_box: [[f64; 3]; 2],
    grass: Option<(wgpu::Buffer, u32)>,
}

/// What the uploaded records were made from.
#[derive(PartialEq)]
struct Seen {
    version: u64,
    lines: u64,
    hidden: bool,
}

/// Ground, weld passes, walls, grass.
struct Pipes {
    ground: crate::later::RenderPipeline,
    blocks: crate::later::RenderPipeline,
    walls: crate::later::RenderPipeline,
    block_walls: crate::later::RenderPipeline,
    /// Drawn over or among filled ground alone.
    ground_weld: Option<crate::later::RenderPipeline>,
    blocks_weld: Option<crate::later::RenderPipeline>,
    grass: Option<crate::later::RenderPipeline>,
}

/// How the ground is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Style {
    Filled,
    /// The Terrain Editor's W/F: its triangles' lines in its own colours.
    Lines,
    /// The Wireframe display: lines coloured by their distance.
    Distance,
}

/// What one view shows of the chunks: which view (its matrix, eye and view
/// distance, and the chunks' version), and each chunk with how far it is.
struct Shown {
    of: ([u32; 16], [u32; 4], u64),
    items: Vec<(f64, u32)>,
    /// Those whose walls (where one terrain ends at another) show.
    walls: Vec<u32>,
}

/// As many views as a frame draws, or thereabouts.
const KEPT_VIEWS: usize = 8;

/// What the pipelines are made from.
struct Maker {
    module: crate::later::ShaderModule,
    layout: wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    hd: bool,
    /// Written; tested alone.
    depth: [wgpu::DepthStencilState; 2],
}

impl Maker {
    fn pipes(&self, device: &crate::later::Device, style: Style, samples: u32) -> Pipes {
        let hd = self.hd;
        let distance = style == Style::Distance;
        // Lines where the adapter draws them, else filled.
        let lines = style != Style::Filled
            && device
                .features()
                .contains(wgpu::Features::POLYGON_MODE_LINE);
        // The Wireframe display draws in the stage's pass, which has no
        // surfaces' data (`draw_surfaces`).
        let data_target = hd && !distance;
        let instance = |size: usize, attributes| wgpu::VertexBufferLayout {
            array_stride: size as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes,
        };
        let recs = || Some(instance(std::mem::size_of::<Rec>(), &REC_ATTRS));
        let pipe = |vs: &str,
                    fs: &str,
                    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                    weld: bool,
                    strip: bool| {
            // The pass's alpha blends; the target keeps its own.
            let blend = wgpu::BlendState {
                color: wgpu::BlendState::ALPHA_BLENDING.color,
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            };
            let mut data: wgpu::ColorTargetState = crate::hd_post::DATA_FORMAT.into();
            if weld {
                data.write_mask = wgpu::ColorWrites::empty();
            }
            let blades = fs == "grass_fs";
            let fs = match (distance, fs) {
                (true, "skirt_fs") => "skirt_wire_fs",
                (true, _) => "ground_wire_fs",
                (false, fs) => fs,
            };
            device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("terrain"),
                layout: Some(&self.layout),
                vertex: crate::later::VertexState {
                    module: &self.module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(crate::later::FragmentState {
                    module: &self.module,
                    entry_point: Some(&(fs.to_owned() + if hd { "_hd" } else { "" })),
                    compilation_options: Default::default(),
                    targets: &[
                        Some(wgpu::ColorTargetState {
                            format: self.format,
                            blend: weld.then_some(blend),
                            write_mask: wgpu::ColorWrites::ALL,
                        }),
                        Some(data),
                    ][..1 + usize::from(data_target)],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: if strip {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    // The ground and its walls are not seen from beneath or
                    // within (owner; Python shows the ground's underside).
                    // The walls' strip is wound the other way about.
                    cull_mode: (!blades).then_some(if strip {
                        wgpu::Face::Back
                    } else {
                        wgpu::Face::Front
                    }),
                    polygon_mode: if lines {
                        wgpu::PolygonMode::Line
                    } else {
                        wgpu::PolygonMode::Fill
                    },
                    ..Default::default()
                },
                depth_stencil: Some(self.depth[usize::from(weld)].clone()),
                multisample: crate::multisample::state(samples),
                multiview_mask: None,
                cache: None,
            })
        };
        let blocks = [
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<BlockVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &BLOCK_ATTRS,
            }),
            recs(),
        ];
        let blades = [Some(instance(std::mem::size_of::<Blade>(), &BLADE_ATTRS))];
        // Neither lines nor the walls' strip are welded or grown.
        let filled = style == Style::Filled;
        Pipes {
            ground: pipe("ground_vs", "ground_fs", &[None, recs()], false, false),
            blocks: pipe("blocks_vs", "ground_fs", &blocks, false, false),
            walls: pipe("skirt_vs", "skirt_fs", &[None, recs()], false, true),
            block_walls: pipe("block_skirt_vs", "skirt_fs", &blocks, false, false),
            ground_weld: filled
                .then(|| pipe("ground_vs", "ground_fs", &[None, recs()], true, false)),
            blocks_weld: filled.then(|| pipe("blocks_vs", "ground_fs", &blocks, true, false)),
            grass: filled.then(|| pipe("grass_vs", "grass_fs", &blades, false, false)),
        }
    }
}

/// What one renderer draws the ground with.
struct By {
    /// By [`Style`]; the line ones are made when first drawn. At one sample a
    /// pixel, and at the view's: made when first drawn too.
    pipes: [[OnceLock<Pipes>; 3]; 2],
    maker: Maker,
    layout: wgpu::BindGroupLayout,
    bind: Option<wgpu::BindGroup>,
}

pub struct Terrain {
    by: Both<By>,
    looks: wgpu::Buffer,
    heights: Heights,
    frame: wgpu::Buffer,
    /// The frame's uniform as last written.
    frame_seen: [f32; 12],
    paints: Paints,
    paint_samp: wgpu::Sampler,
    /// Advanced's: the array of the layers' normal maps (its version), a
    /// stand-in while there is none.
    normals: Option<(wgpu::TextureView, u64)>,
    records: wgpu::Buffer,
    /// By detail: its triangles.
    indices: Vec<(u32, wgpu::Buffer, u32)>,
    blocks: HashMap<u64, (wgpu::Buffer, u32)>,
    grass: HashMap<u64, (wgpu::Buffer, u32)>,
    /// How much of the grass's distance is drawn (`Knob::Grass`).
    grass_share: f32,
    items: Vec<Item>,
    /// Moves when `items` are made again, and what of them the last views show.
    made: u64,
    shown: Vec<Shown>,
    set: Option<Arc<TerrainSet>>,
    seen: Option<Seen>,
    started: std::time::Instant,
    version: u64,
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    [looks, heights, frame]: [&wgpu::Buffer; 3],
    paint: &wgpu::TextureView,
    samp: &wgpu::Sampler,
    normals: Option<&wgpu::TextureView>,
) -> wgpu::BindGroup {
    let resources = [
        looks.as_entire_binding(),
        heights.as_entire_binding(),
        frame.as_entire_binding(),
        wgpu::BindingResource::TextureView(paint),
        wgpu::BindingResource::Sampler(samp),
    ];
    let entries: Vec<wgpu::BindGroupEntry> = resources
        .into_iter()
        .chain(normals.map(wgpu::BindingResource::TextureView))
        .enumerate()
        .map(|(i, resource)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource,
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("terrain"),
        layout,
        entries: &entries,
    })
}

/// The pass's WGSL, walking its cells' lights as the prelude does.
fn shader(prelude: &str) -> String {
    let to = if prelude.contains("subgroupOr(") {
        "subgroupOr("
    } else {
        "("
    };
    include_str!("terrain.wgsl").replace("CELLS_OF(", to)
}

impl By {
    fn new(b: &Build<'_>) -> By {
        let module = b.module("terrain", &shader(b.prelude));
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let buf = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let storage = wgpu::BufferBindingType::Storage { read_only: true };
        let array = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        };
        let samp = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let frag = wgpu::ShaderStages::FRAGMENT;
        let entries: Vec<wgpu::BindGroupLayoutEntry> = [
            (both, buf(storage)),
            (wgpu::ShaderStages::VERTEX, buf(storage)),
            (both, buf(wgpu::BufferBindingType::Uniform)),
            (frag, array),
            (frag, samp),
            // Advanced's normal maps.
            (frag, array),
        ][..5 + usize::from(b.hd)]
            .iter()
            .copied()
            .enumerate()
            .map(|(i, (visibility, ty))| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility,
                ty,
                count: None,
            })
            .collect();
        let layout = b
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("terrain"),
                entries: &entries,
            });
        let pipe_layout = b.layout("terrain", &[&layout]);
        let maker = Maker {
            module,
            layout: pipe_layout,
            format: b.format,
            hd: b.hd,
            depth: [b.depth(true), b.depth(false)],
        };
        let pipes: [[OnceLock<Pipes>; 3]; 2] = Default::default();
        let _ = pipes[0][Style::Filled as usize].set(maker.pipes(b.device, Style::Filled, 1));
        By {
            pipes,
            maker,
            layout,
            bind: None,
        }
    }
}

impl Terrain {
    pub fn new(b: &Build<'_>) -> Terrain {
        let storage = wgpu::BufferUsages::STORAGE;
        let looks = buffer(
            b.device,
            "terrain looks",
            std::mem::size_of::<Look>() as u64,
            storage,
        );
        let heights = buffer(b.device, "terrain heights", 16, storage);
        let frame = buffer(b.device, "terrain frame", 48, wgpu::BufferUsages::UNIFORM);
        let (tex, view) = paint_array(b.device, 1);
        // `PAINT_ANISOTROPY` 4, smooth between levels, held at its edge.
        let paint_samp = b.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("terrain paint"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });
        let mut made = Terrain {
            by: Both::new(By::new(b)),
            looks,
            heights: Heights {
                buf: heights,
                used: 0,
                free: HashMap::new(),
                held: HashMap::new(),
            },
            frame,
            frame_seen: [f32::NAN; 12],
            paints: Paints {
                tex,
                view,
                layers: 1,
                free: vec![0],
                held: HashMap::new(),
            },
            paint_samp,
            normals: None,
            records: buffer(
                b.device,
                "terrain records",
                4096,
                wgpu::BufferUsages::VERTEX,
            ),
            indices: Vec::new(),
            blocks: HashMap::new(),
            grass: HashMap::new(),
            grass_share: 1.0,
            items: Vec::new(),
            made: 0,
            shown: Vec::new(),
            set: None,
            seen: None,
            started: std::time::Instant::now(),
            version: 0,
        };
        made.rebind(b.device);
        made
    }

    /// Bind what is bound again, for each renderer there is.
    fn rebind(&mut self, device: &wgpu::Device) {
        let bufs = [&self.looks, &self.heights.buf, &self.frame];
        let (paint, samp) = (&self.paints.view, &self.paint_samp);
        let c = self.by.classic_mut();
        c.bind = Some(bind(device, &c.layout, bufs, paint, samp, None));
        if let (Some(a), Some((normals, _))) = (self.by.advanced_mut(), &self.normals) {
            a.bind = Some(bind(device, &a.layout, bufs, paint, samp, Some(normals)));
        }
    }

    /// Upload what is new of the terrains' chunks, free what went, and
    /// write the records that draw them. Whether the bind group is stale.
    fn sync_chunks(
        &mut self,
        s: &mut Sync<'_>,
        src: &Source,
        tables: &[fio_sim::terrain::table::Table],
    ) -> bool {
        let mut rebind = false;
        // The looks, when the terrains are others.
        if !self.set.as_ref().is_some_and(|h| Arc::ptr_eq(h, &src.set)) {
            self.set = Some(src.set.clone());
            let looks: Vec<Look> = src
                .set
                .terrains
                .iter()
                .zip(src.frames.iter())
                .map(|(t, f)| look(t, f))
                .collect();
            let bytes: &[u8] = bytemuck::cast_slice(&looks);
            if bytes.len() as u64 > self.looks.size() {
                self.looks = buffer(
                    s.device,
                    "terrain looks",
                    bytes.len() as u64,
                    wgpu::BufferUsages::STORAGE,
                );
                rebind = true;
            }
            if !bytes.is_empty() {
                s.queue.write_buffer(&self.looks, 0, bytes);
                s.uploaded += bytes.len();
            }
            let tiles: Vec<&Arc<Tile>> = src.paint.iter().flat_map(|p| p.tiles.values()).collect();
            rebind |= self.paints.sync(s, &tiles);
        }
        // Free first: a chunk rebuilt takes the place it had.
        let mut live: HashSet<u64> = HashSet::new();
        for c in tables.iter().flat_map(|t| t.chunks.values()) {
            live.extend(c.grid.as_ref().map(|b| b.id));
            live.extend(c.blocks.as_ref().map(|b| b.id));
            live.extend(c.grass.as_ref().map(|b| b.id));
        }
        let free = &mut self.heights.free;
        self.heights.held.retain(|id, &mut (at, res)| {
            live.contains(id) || {
                free.entry(res).or_default().push(at);
                false
            }
        });
        self.blocks.retain(|id, _| live.contains(id));
        let grown = self.grass_share > 0.0;
        self.grass.retain(|id, _| grown && live.contains(id));
        fn own<T: bytemuck::Pod>(
            s: &mut Sync<'_>,
            held: &mut HashMap<u64, (wgpu::Buffer, u32)>,
            id: u64,
            data: &[T],
        ) -> Option<(wgpu::Buffer, u32)> {
            if data.is_empty() {
                return None;
            }
            let b = held.entry(id).or_insert_with(|| {
                let bytes: &[u8] = bytemuck::cast_slice(data);
                let b = buffer(
                    s.device,
                    "terrain chunk",
                    bytes.len() as u64,
                    wgpu::BufferUsages::VERTEX,
                );
                s.queue.write_buffer(&b, 0, bytes);
                s.uploaded += bytes.len();
                (b, data.len() as u32)
            });
            Some(b.clone())
        }
        let mut recs: Vec<Rec> = Vec::new();
        self.items.clear();
        for (i, ((t, f), table)) in src
            .set
            .terrains
            .iter()
            .zip(src.frames.iter())
            .zip(tables)
            .enumerate()
        {
            if !t.enabled {
                continue;
            }
            // In the order of their places, whatever the map's.
            let mut coords: Vec<_> = table.chunks.iter().filter(|(_, c)| c.is_built()).collect();
            coords.sort_unstable_by_key(|(k, _)| **k);
            for (&coord, c) in coords {
                let origin = t.chunk_origin(coord);
                let size = t.chunk_size;
                let mut base = 0;
                if let Some(g) = &c.grid {
                    base = match self.heights.held.get(&g.id) {
                        Some(&(at, _)) => at,
                        None => {
                            let (at, grown) =
                                self.heights
                                    .place(s, g.id, c.res, g.data.heights.len() as u32);
                            rebind |= grown;
                            let bytes: &[u8] = bytemuck::cast_slice(&g.data.heights);
                            s.queue
                                .write_buffer(&self.heights.buf, u64::from(at) * 4, bytes);
                            s.uploaded += bytes.len();
                            at
                        }
                    };
                    if !self.indices.iter().any(|x| x.0 == c.res) {
                        let ids = grid_indices(c.res);
                        let b = buffer(
                            s.device,
                            "terrain indices",
                            ids.len() as u64 * 4,
                            wgpu::BufferUsages::INDEX,
                        );
                        s.queue.write_buffer(&b, 0, bytemuck::cast_slice(&ids));
                        s.uploaded += ids.len() * 4;
                        self.indices.push((c.res, b, ids.len() as u32));
                    }
                }
                let blocks = c
                    .blocks
                    .as_ref()
                    .and_then(|b| own(s, &mut self.blocks, b.id, &b.data));
                let grass = c
                    .grass
                    .as_ref()
                    .filter(|_| self.grass_share > 0.0)
                    .and_then(|b| own(s, &mut self.grass, b.id, &b.data));
                let paint = src.paint[i]
                    .tiles
                    .get(&coord)
                    .and_then(|p| self.paints.held.get(&(Arc::as_ptr(p) as usize)));
                // How many of its quads lie between the points each side
                // (low x, high x, low z, high z) shares with the next chunk.
                let mut steps = 0;
                for (n, (dx, dz)) in [(-1, 0), (1, 0), (0, -1), (0, 1)].into_iter().enumerate() {
                    let next = table.chunks.get(&(coord.0 + dx, coord.1 + dz));
                    let res = next.filter(|c| c.is_built()).map_or(0, |c| c.res);
                    steps |= side_step(c.res, res) << (8 * n);
                }
                let span = |[lo, hi]: [f64; 2]| {
                    (
                        lo as f32,
                        if hi as f32 - lo as f32 > 0.0 {
                            hi as f32 - lo as f32
                        } else {
                            1.0
                        },
                    )
                };
                // The whole terrain's range of heights (its weld group's), where
                // Python takes the chunk's own: a biome's colours meet along
                // every chunk's side.
                let (lo, wide) = span(f.range);
                let own_rec = Rec {
                    at: [
                        origin[0] as f32,
                        origin[1] as f32,
                        (size / f64::from(c.res.max(1))) as f32,
                        lo,
                    ],
                    more: [wide, 0.0, 0.0, 0.0],
                    c: [c.res, base, i as u32, i as u32],
                    d: [paint.map_or(0, |p| p.1 + 1), 0, 0, steps],
                };
                let first = recs.len() as u32;
                recs.push(own_rec);
                let mut welds = 0;
                if let Some(w) = &f.weld {
                    for (n, l) in w.looks.iter().take(WELD_MAX - 1).enumerate() {
                        let r = l.rect;
                        let near = origin[0] < r[1] + w.reach
                            && origin[0] + size > r[0] - w.reach
                            && origin[1] < r[3] + w.reach
                            && origin[1] + size > r[2] - w.reach;
                        if near {
                            let (lo, wide) = span(src.frames[l.terrain].range);
                            let mut r = own_rec;
                            (r.at[3], r.more[0]) = (lo, wide);
                            r.c[3] = l.terrain as u32;
                            r.d[1] = n as u32 + 1;
                            recs.push(r);
                            welds += 1;
                        }
                    }
                }
                let mut walls = 0;
                let mut wall_box = [[0.0; 3]; 2];
                if let Some(k) = f.skirt.as_ref().filter(|_| c.grid.is_some()) {
                    for (side, _) in t.edge_sides(coord).into_iter().enumerate().filter(|x| x.1) {
                        let mut r = own_rec;
                        r.d[2] = side as u32;
                        recs.push(r);
                        walls += 1;
                    }
                    // `skirt_visible`: down to the foot, out by the lean.
                    let bottom = c.low.min(k.floor);
                    let reach = (c.high - bottom).max(0.0) * k.lean;
                    wall_box = [
                        [origin[0] - reach, bottom, origin[1] - reach],
                        [
                            origin[0] + size + reach,
                            c.high + 1.0,
                            origin[1] + size + reach,
                        ],
                    ];
                }
                self.items.push(Item {
                    terrain: i,
                    origin,
                    size,
                    y: [c.low, c.high],
                    lines: s.scene.terrain.lines.contains(&t.id),
                    blocks,
                    cliffs: c.cliffs,
                    res: if c.grid.is_some() { c.res } else { 0 },
                    rec: first,
                    welds,
                    walls,
                    wall_box,
                    grass,
                });
            }
        }
        let bytes: &[u8] = bytemuck::cast_slice(&recs);
        if bytes.len() as u64 > self.records.size() {
            self.records = buffer(
                s.device,
                "terrain records",
                (bytes.len() as u64).next_power_of_two(),
                wgpu::BufferUsages::VERTEX,
            );
        }
        if !bytes.is_empty() {
            s.queue.write_buffer(&self.records, 0, bytes);
            s.uploaded += bytes.len();
        }
        rebind
    }

    fn view_of(&self, view: &View<'_>) -> ([u32; 16], [u32; 4], u64) {
        let aspect = view.size[0] as f32 / view.size[1].max(1) as f32;
        let [x, y, z] = view.cam.pos;
        (
            view.cam.view_proj(aspect, view.far).map(f32::to_bits),
            [x, y, z, view.far].map(f32::to_bits),
            self.made,
        )
    }

    fn draw_all(&self, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        if view.display == Display::Wireframe {
            return self.draw_style(pass, view, Style::Distance);
        }
        if self.items.iter().any(|i| !i.lines) {
            self.draw_style(pass, view, Style::Filled);
        }
        if self.items.iter().any(|i| i.lines) {
            self.draw_style(pass, view, Style::Lines);
        }
    }

    fn draw_style(&self, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>, style: Style) {
        if self.items.is_empty() {
            return;
        }
        let of = self.view_of(view);
        let Some(shown) = self.shown.iter().find(|s| s.of == of) else {
            return;
        };
        let of_style = |i: &&Item| match style {
            Style::Distance => true,
            _ => i.lines == (style == Style::Lines),
        };
        let items = shown.items.iter();
        let seen: Vec<(f64, &Item)> = items
            .map(|&(d2, i)| (d2, &self.items[i as usize]))
            .filter(|(_, i)| of_style(i))
            .collect();
        let by = self.by.of(view.hd);
        let p = by.pipes[usize::from(view.samples > 1)][style as usize].get_or_init(|| {
            let device = crate::later::Device::new(view.device);
            by.maker.pipes(&device, style, view.samples)
        });
        pass.set_bind_group(3, by.bind.as_ref(), &[]);
        pass.set_vertex_buffer(1, self.records.slice(..));
        let field = |pass: &mut wgpu::RenderPass<'_>, pipe: &wgpu::RenderPipeline, weld: bool| {
            pass.set_pipeline(pipe);
            for (res, buf, n) in &self.indices {
                let mut bound = false;
                for (_, i) in seen
                    .iter()
                    .filter(|(_, i)| i.res == *res && (!weld || i.welds > 0))
                {
                    if !bound {
                        pass.set_index_buffer(buf.slice(..), wgpu::IndexFormat::Uint32);
                        bound = true;
                    }
                    if weld {
                        // In the passes' order: each blends over those before.
                        for r in i.rec + 1..=i.rec + i.welds {
                            pass.draw_list_indexed(0..*n, 0, r..r + 1);
                        }
                    } else {
                        pass.draw_list_indexed(0..*n, 0, i.rec..i.rec + 1);
                    }
                }
            }
        };
        let blocky = |pass: &mut wgpu::RenderPass<'_>, pipe: &wgpu::RenderPipeline, weld: bool| {
            pass.set_pipeline(pipe);
            for (_, i) in seen.iter().filter(|(_, i)| !weld || i.welds > 0) {
                let Some((buf, n)) = &i.blocks else { continue };
                let n = n - i.cliffs;
                pass.set_vertex_buffer(0, buf.slice(..));
                if weld {
                    for r in i.rec + 1..=i.rec + i.welds {
                        pass.draw_list(0..n, r..r + 1);
                    }
                } else {
                    pass.draw_list(0..n, i.rec..i.rec + 1);
                }
            }
        };
        let any_blocks = seen.iter().any(|(_, i)| i.blocks.is_some());
        let any_weld = seen.iter().any(|(_, i)| i.welds > 0);
        if !seen.is_empty() {
            field(pass, &p.ground, false);
            if any_blocks {
                blocky(pass, &p.blocks, false);
            }
            if seen.iter().any(|(_, i)| i.cliffs > 0) {
                pass.set_pipeline(&p.block_walls);
                for (_, i) in seen.iter().filter(|(_, i)| i.cliffs > 0) {
                    let Some((buf, n)) = &i.blocks else { continue };
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw_list(n - i.cliffs..*n, i.rec..i.rec + 1);
                }
            }
        }
        let mut set = false;
        let walls = shown.walls.iter().map(|&i| &self.items[i as usize]);
        for i in walls.filter(of_style) {
            if !set {
                pass.set_pipeline(&p.walls);
                set = true;
            }
            let r = i.rec + 1 + i.welds;
            pass.draw_strip(0..2 * (i.res + 1), r..r + i.walls);
        }
        if let (true, Some(ground), Some(blocks)) = (any_weld, &p.ground_weld, &p.blocks_weld) {
            field(pass, ground, true);
            if any_blocks {
                blocky(pass, blocks, true);
            }
        }
        let Some(grass) = &p.grass else { return };
        let mut set = false;
        for (d, i) in &seen {
            let Some((buf, n)) = &i.grass else { continue };
            let far = MAX_DISTANCE * f64::from(self.grass_share);
            if *d > far * far {
                break;
            }
            if !set {
                pass.set_pipeline(grass);
                set = true;
            }
            // (`grass_vs`: the look and the detail in the vertex's number.)
            let far = u32::from(*d >= GRASS_NEAR * GRASS_NEAR);
            let first = (i.terrain as u32 * 2 + far) * 32;
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw_list(first..first + GRASS_VERTICES[far as usize], 0..*n);
        }
    }
}

impl ScenePass for Terrain {
    fn name(&self) -> &'static str {
        "terrain"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.by.set_advanced(b.map(By::new));
        self.normals = b.map(|b| (paint_array(b.device, 1).1, 0));
        if let Some(b) = b {
            self.rebind(b.device);
        }
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let view = &s.scene.terrain;
        let hidden = view.hidden || view.ground.source().is_none();
        if self.grass_share != 1.0 - view.less_grass {
            self.grass_share = 1.0 - view.less_grass;
            self.seen = None;
        }
        let seen = Seen {
            version: view.ground.version,
            lines: view.lines_version,
            hidden,
        };
        let layers = view.layers;
        let animating = view.animating;
        let mut rebind = false;
        if self.seen.as_ref() != Some(&seen) {
            if hidden {
                self.items.clear();
            } else {
                // Taken out while it is read: the upload counts into `s`.
                let ground = std::mem::take(&mut s.scene.terrain.ground);
                if let Some(src) = ground.source() {
                    rebind = self.sync_chunks(s, src, &ground.tables);
                }
                s.scene.terrain.ground = ground;
            }
            self.seen = Some(seen);
            self.made += 1;
            self.version += 1;
        }
        if hidden {
            return;
        }
        // The layers' textures as they are drawn, their normal maps.
        let mut f = [0.0f32; 12];
        if let (Some(ids), Some(t)) = (layers, s.scene.textures.as_ref()) {
            let white = t.map[fio_app::textures::MISSING as usize];
            let drawn = ids.map(|id| t.map[id as usize]);
            f[9] = f32::from(u8::from(drawn.iter().all(|d| *d != white)));
            for k in 0..4 {
                f[k] = f32::from_bits(drawn[k]);
            }
        }
        f[4..8].fill(-1.0);
        f[10] = 1.0;
        if let Some(m) = s.materials.filter(|_| s.advanced) {
            f[10] = m.lod_scale();
            if let Some(ids) = layers {
                let (slots, view) = m.layer_maps(ids);
                f[4..8].copy_from_slice(&slots);
                if let Some((view, version)) = view {
                    if self.normals.as_ref().is_some_and(|n| n.1 != version) {
                        self.normals = Some((view.clone(), version));
                        rebind = true;
                    }
                }
            }
        }
        // The wind's clock, while blades are near.
        f[8] = if animating {
            fio_app::clock::since(self.started) as f32
        } else {
            self.frame_seen[8]
        };
        if f[8].is_nan() {
            f[8] = 0.0;
        }
        if f.map(f32::to_bits) != self.frame_seen.map(f32::to_bits) {
            self.frame_seen = f;
            s.queue
                .write_buffer(&self.frame, 0, bytemuck::cast_slice(&f));
            s.uploaded += 48;
            self.version += 1;
        }
        if rebind {
            self.rebind(s.device);
        }
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Opaque]
    }

    /// The chunks the view shows, nearest first: what they hide is not
    /// shaded. Found again when the view or the chunks changed.
    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        let of = self.view_of(view);
        self.shown.retain(|s| s.of.2 == self.made);
        if self.items.is_empty() || self.shown.iter().any(|s| s.of == of) {
            return;
        }
        if self.shown.len() == KEPT_VIEWS {
            self.shown.remove(0);
        }
        let aspect = view.size[0] as f32 / view.size[1].max(1) as f32;
        let planes = fio_app::cull::planes_of(&view.cam.view_proj(aspect, view.far))
            .map(|p| p.map(f64::from));
        let at = view.cam.pos.map(f64::from);
        let dist = |i: &Item| {
            let dx = (i.origin[0] - at[0])
                .max(at[0] - i.origin[0] - i.size)
                .max(0.0);
            let dz = (i.origin[1] - at[2])
                .max(at[2] - i.origin[1] - i.size)
                .max(0.0);
            dx * dx + dz * dz
        };
        let there = |i: &Item| visible(i.origin, i.size, Some(i.y), &planes);
        let mut items: Vec<(f64, u32)> = (0..)
            .zip(&self.items)
            .filter(|(_, i)| there(i))
            .map(|(n, i)| (dist(i), n))
            // Nothing past the view distance.
            .filter(|(d2, _)| *d2 <= f64::from(view.far).powi(2))
            .collect();
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        let stands = |i: &Item| {
            i.walls > 0
                && planes.iter().all(|&[a, b, c, d]| {
                    let k = |n: f64, axis: usize| n * i.wall_box[usize::from(n >= 0.0)][axis];
                    k(a, 0) + k(b, 1) + k(c, 2) + d >= 0.0
                })
        };
        let walls = (0..).zip(&self.items).filter(|(_, i)| stands(i));
        let walls = walls.map(|(n, _)| n).collect();
        self.shown.push(Shown { of, items, walls });
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        // (Advanced's Wireframe display has no surfaces pass.)
        if !view.hd || view.display == Display::Wireframe {
            self.draw_all(pass, view);
        }
    }

    fn free_samples(&mut self) {
        for by in self.by.all_mut() {
            by.pipes[1] = Default::default();
        }
    }

    fn draw_surfaces(&self, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        self.draw_all(pass, view);
    }
}

#[cfg(test)]
mod tests {
    use super::side_step;
    use fio_sim::terrain::table::LOD_RESOLUTIONS;

    /// Two chunks at different details draw their shared side through the
    /// same points.
    #[test]
    fn details_meet_at_shared_points() {
        for a in LOD_RESOLUTIONS {
            assert_eq!(side_step(a, a), 1);
            assert_eq!(side_step(a, 0), 1);
            for b in LOD_RESOLUTIONS {
                let (s, t) = (side_step(a, b), side_step(b, a));
                assert_eq!((a % s, b % t, a / s), (0, 0, b / t));
            }
        }
        assert_eq!((side_step(48, 32), side_step(32, 48)), (3, 2));
    }

    /// The pass's shader parses and validates, with and without subgroups.
    #[test]
    fn the_terrain_shader_validates() {
        use wgpu::naga;
        // (At each count of lights a card may take: 128, 256 and 512.)
        for (subgroups, rows) in [false, true].map(|s| [1, 2, 4].map(|r| (s, r))).concat() {
            for advanced in [false, true] {
                let prelude = crate::gfx::shader_3d(subgroups, advanced, true, rows);
                let own = crate::passes::wgsl_for(advanced, &super::shader(&prelude));
                let src = format!("{prelude}\n{own}");
                let module = naga::front::wgsl::parse_str(&src)
                    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
                let caps = if subgroups {
                    naga::valid::Capabilities::all()
                } else {
                    naga::valid::Capabilities::default()
                };
                if let Err(e) =
                    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), caps)
                        .subgroup_stages(naga::valid::ShaderStages::all())
                        .subgroup_operations(naga::valid::SubgroupOperationSet::all())
                        .validate(&module)
                {
                    panic!("{}", e.emit_to_string(&src));
                }
            }
        }
    }
}
