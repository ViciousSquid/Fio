//! The model pass (`renderer/forward/passes.py::draw_models_instanced`,
//! Advanced's `hd_high/passes.py` the same with `fioShade`): every entity
//! row drawn as a model, instanced, one draw per run of a recipe and part
//! (its opaque groups, then its clear ones blended without depth writes),
//! double-sided as Python's (the cull face is off for models).
//!
//! The data is `fio_app::models` (made only when the entity table or a
//! model changed). Here, each frame: a model loaded since is uploaded once
//! (its own vertex buffer; the CPU copy is dropped), the materials when
//! they grew, and the instances -- all of them when all were planned again,
//! else only those rewritten (coalesced ranges). An idle frame uploads
//! nothing. Which instances are within the view distance is found once a
//! view ([`Near`]), and again only when its eye or an instance moved.
//!
//! Classic shades as `lit.frag` / `textured.frag` (the instanced
//! variants): `(0.1 + ambient) * base` plus the lamps and light volumes as
//! the world's, the group's emission, fog; opacity = texel alpha x group
//! alpha x the row's fade. Advanced as the HD `_TEXTURED_MAIN` /
//! `_LIT_MAIN` + `fioShade`: linear albedo, an MTL's `Ke` as emission, a
//! group's own roughness / metalness (`Pr` / `Pm`) or the environment's.
//!
//! Stages: the opaque and editor rows at [`Stage::Opaque`]; the fading rows
//! at [`Stage::Decals`] (after the opaque world and the sky, before the
//! sprites), blended without depth writes, as Python draws them after
//! `glEnable(GL_BLEND); glDepthMask(GL_FALSE)`. Advanced draws the
//! standing rows' opaque groups in the world's own pass instead
//! ([`ScenePass::draw_surfaces`]), with the surfaces' data, so that a
//! smooth one is reflected by the resolve as Python's surface programs
//! are (alpha = its reflectance); their clear groups stay at `Opaque`.

use super::{Both, Build, LampCaster, ScenePass, Sides, Stage, SunCasters, Sync, View};
use fio_app::drawn::Draw as _;
use std::ops::Range;
use std::sync::OnceLock;

use fio_app::brush_shapes::Display;
use fio_app::models::{GpuMaterial, Kind, ModelInstance, Run, EDITOR, FADING};
use fio_world::change_log::ChangeLog;
use fio_world::fasthash::{FastMap, FastSet};

pub struct Models {
    by: Both<By>,
    mat_buf: wgpu::Buffer,
    inst_buf: wgpu::Buffer,
    /// Per model id: its vertex buffer once uploaded.
    meshes: Vec<Option<wgpu::Buffer>>,
    /// Per model id: what it is drawn with from far off ([`FAR`]), where that
    /// is much less than the whole of it.
    far: Vec<[Option<FarMesh>; FAR.len()]>,
    /// The same of [`COARSE`].
    coarse: Vec<Option<FarMesh>>,
    /// Each mesh's sphere ([`ball_of`]) and each instance's, in the world:
    /// what is within the view distance ([`near_runs`]).
    balls: Vec<[f32; 4]>,
    places: Vec<[f32; 4]>,
    /// Where the lamps' maps have each instance: its place when it last
    /// went further than [`STILL`], or turned.
    lamp_places: Vec<[f32; 4]>,
    near: Near,
    /// Instances moved, for the sun's map: where they were and are, each
    /// with a version ([`ScenePass::sun_casters_moved`]).
    sun: ChangeLog<[u32; 4]>,
    /// The same for the lamps' maps, which a small thing that turns where it
    /// stands (a tape reel) does not touch ([`turn_of`]).
    lamps: ChangeLog<[u32; 4]>,
    /// How each instance is turned ([`turn_of`]).
    turns: Vec<u32>,
    /// The sun's standing map (sun_map.rs): each instance's row and what it
    /// is drawn as ([`drawn_as`]); the rows that map holds, each as what;
    /// which instances those are now, and how many; and the rows that have
    /// moved before, which no standing map holds, each with when it last
    /// did (`sun_clock`, one more each [`ScenePass::sync`]).
    sun_rows: Vec<u32>,
    sun_as: Vec<u64>,
    sun_still: FastMap<u32, u64>,
    sun_stands: Vec<bool>,
    sun_standing: usize,
    sun_restless: FastMap<u32, u64>,
    sun_clock: u64,
    /// `Models::kinds`.
    kinds: Vec<Kind>,
    /// The runs as last taken (a copy: the pass draws from it).
    runs: Vec<Run>,
    seen_plan: Option<u64>,
    seen_runs: u64,
    seen_materials: Option<u64>,
    /// Bumped by every upload; the redraw key.
    key: u64,
    /// How much of the view distance models are drawn to (`Knob::ModelDistance`).
    distance: f32,
    /// How far off they keep their finer shapes (`Knob::ModelDetail`, 1: as
    /// [`FAR`] has it), and how many pixels one has to be across
    /// (`Knob::SmallObjects`).
    detail: f32,
    small: f32,
}

/// What the last views drawn have in view.
#[derive(Default)]
struct Near {
    views: Vec<NearView>,
}

/// How many shapes a model may be drawn with: the whole of it, and [`FAR`].
const LEVELS: usize = FAR.len() + 1;

/// A model far off is drawn with fewer triangles: from this many of its
/// sphere's radii away, with corners that lie within a cell of this many to
/// the radius made one ([`far_of`]). At the nearest it is drawn so, a cell is
/// under two pixels of a picture 1,700 high. (Rust only. A furnished office
/// is some 8 million triangles of models in one view, nine in ten of them
/// more than 1,024 units off, where a terminal of 28,766 is 60 pixels wide.)
/// The first is for the big ones, which one is never seven radii away from in
/// a room: only a model of [`BIG`] corners has it. A lower picture has them
/// from nearer by, a higher one from farther off ([`tall`]).
const FAR: [(f32, f32); 3] = [(3.5, 128.0), (7.0, 64.0), (18.5, 24.0)];

/// 3,000 triangles.
const BIG: usize = 9_000;

/// What the distances of [`FAR`] are multiplied by in a picture so high.
fn tall(height: u32) -> f32 {
    (height as f32 / 1700.0).clamp(0.25, 2.0)
}

/// Whether a shape of `corners` is worth having beside one of `before`: half
/// of it, or a thousand triangles less.
fn worth(corners: usize, before: usize) -> bool {
    corners > 0 && (corners * 2 <= before || corners + 3_000 <= before)
}

/// ... and in the sun's map, whose texels are some units wide, one simpler
/// still, of this many cells to the radius: a cup or a telephone is three of
/// them across, and up to 7,000 triangles.
const COARSE: f32 = 8.0;

/// `FIO_FAR_MODELS=0` draws every model whole at any distance, to hold a
/// picture or a frame's time against.
fn far_models() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FIO_FAR_MODELS").map_or(true, |v| v.trim() != "0"))
}

/// One far shape of a model.
struct FarMesh {
    buf: wgpu::Buffer,
    /// Of the model's first `n` triangles, how many are in it, for every `n`:
    /// where a group of the model's vertices lies here ([`FarMesh::of`]).
    kept: Vec<u32>,
}

impl FarMesh {
    /// The vertices here of the model's own `group` (whole triangles).
    fn of(&self, group: &Range<u32>) -> Range<u32> {
        let at = |v: u32| self.kept.get(v as usize / 3).copied().unwrap_or(0) * 3;
        at(group.start)..at(group.end)
    }
}

/// One view's: of the runs in turn, the ranges of instances to draw with
/// each shape (the whole model first).
struct NearView {
    of: NearOf,
    /// Each run's ranges, in `ranges`.
    runs: Vec<[Range<usize>; LEVELS]>,
    ranges: [Vec<Range<u32>>; LEVELS],
}

/// What a view's choice depends on.
#[derive(Clone, Copy, PartialEq)]
struct NearOf {
    /// The eye, and how far is drawn from it.
    eye: [f32; 4],
    /// How far off what is there for its looks is drawn.
    most: f32,
    /// [`tall`] of its picture, and the detail asked for.
    tall: f32,
    /// What is of a smaller radius than so many times how far off it is is
    /// left out.
    small: f32,
    sides: Sides,
    /// A probe's: monsters are left out.
    probe: bool,
    /// The instances' version.
    key: u64,
}

/// Instances changed this near each other are written in one go, with those
/// between: a write is dearer than the bytes it carries.
const NEXT_TO: u32 = 16;

/// As many views as a frame draws, or thereabouts.
const NEAR_VIEWS: usize = 8;

const INSTANCE_ATTRS: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
    4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
    8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Uint32x2, 12 => Float32x4
];
const VERTEX_ATTRS: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Uint32];

fn storage(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn instances(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("model instances"),
        size: size.max(std::mem::size_of::<ModelInstance>() as u64),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Group 3: the rows, and Advanced's material maps.
fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buf: &wgpu::Buffer,
    maps: Option<&crate::hd_material_gpu::HdMaterials>,
) -> wgpu::BindGroup {
    let mut entries = maps.map_or(Vec::new(), |m| m.entries());
    entries.push(wgpu::BindGroupEntry {
        binding: 0,
        resource: buf.as_entire_binding(),
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("model materials"),
        layout,
        entries: &entries,
    })
}

/// What one renderer draws them with.
struct By {
    /// Opaque (depth writes), blended (none); Advanced's opaque one writes
    /// the surfaces' data as well.
    pipes: [crate::later::RenderPipeline; 2],
    /// The same at the view's samples a pixel, made when first drawn.
    many: [OnceLock<crate::later::RenderPipeline>; 2],
    /// The same of the Models whose back faces are hidden: at one sample a
    /// pixel, then at the frame's.
    one_sided: [[OnceLock<crate::later::RenderPipeline>; 2]; 2],
    /// The Wireframe display's, made when first drawn; at one sample a
    /// pixel, at the view's.
    wire: [OnceLock<crate::later::RenderPipeline>; 2],
    maker: Maker,
    layout: wgpu::BindGroupLayout,
    /// Made again when the rows' buffer or the material maps' textures are
    /// (the maps' `bound`; Classic has none).
    bind: Option<(u64, wgpu::BindGroup)>,
}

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
    /// The opaque groups', or the blended ones'. (Advanced's opaque rows are
    /// drawn in the world's pass, `draw_surfaces`.)
    fn surface(
        &self,
        device: &crate::later::Device,
        blended: bool,
        one_sided: bool,
        samples: u32,
    ) -> crate::later::RenderPipeline {
        let entry = match (self.hd, blended) {
            (false, false) => "model_fs",
            (false, true) => "model_fs_blend",
            (true, false) => "model_fs_hd",
            (true, true) => "model_fs_hd_blend",
        };
        self.pipe(device, entry, blended, self.hd && !blended, false, one_sided, samples)
    }

    /// `lines`: the triangles as lines, where the adapter has them.
    #[allow(clippy::too_many_arguments)]
    fn pipe(
        &self,
        device: &crate::later::Device,
        entry: &str,
        blended: bool,
        surface: bool,
        lines: bool,
        one_sided: bool,
        samples: u32,
    ) -> crate::later::RenderPipeline {
        let lines = lines
            && device
                .features()
                .contains(wgpu::Features::POLYGON_MODE_LINE);
        device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("models"),
            layout: Some(&self.layout),
            vertex: crate::later::VertexState {
                module: &self.module,
                entry_point: Some("model_vs"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<fio_app::model_obj::ModelVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &VERTEX_ATTRS,
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<ModelInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &INSTANCE_ATTRS,
                    }),
                ],
            },
            fragment: Some(crate::later::FragmentState {
                module: &self.module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: blended.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    // Advanced's opaque rows: the surfaces' data too.
                    surface.then(|| crate::hd_post::DATA_FORMAT.into()),
                ][..1 + usize::from(surface)],
            }),
            // Double-sided, as an OBJ's winding is the asset's own, unless
            // the Model says to hide its back faces.
            primitive: wgpu::PrimitiveState {
                cull_mode: one_sided.then_some(wgpu::Face::Back),
                polygon_mode: if lines {
                    wgpu::PolygonMode::Line
                } else {
                    wgpu::PolygonMode::Fill
                },
                ..Default::default()
            },
            depth_stencil: Some(self.depth[usize::from(blended)].clone()),
            multisample: crate::multisample::state(samples),
            multiview_mask: None,
            cache: None,
        })
    }
}

impl By {
    fn new(b: &Build<'_>) -> By {
        // The 3D prelude walks its cells' lights with subgroups where it
        // can (`CELLS_OF`); this shader does as the prelude does.
        let wgsl = if b.prelude.contains("subgroupOr(") {
            SHADER.replace("CELLS_OF(", "subgroupOr(")
        } else {
            SHADER.replace("CELLS_OF(", "(")
        };
        let module = b.module("models", &wgsl);
        let own = b
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model materials"),
                entries: &{
                    // The rows, then Advanced's material maps.
                    let mut entries = match b.hd {
                        true => crate::hd_material_gpu::HdMaterials::layout_entries(),
                        false => Vec::new(),
                    };
                    entries.push(wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    });
                    entries
                },
            });
        let layout = b.layout("models", &[&own]);
        let maker = Maker {
            module,
            layout,
            format: b.format,
            hd: b.hd,
            depth: [b.depth(true), b.depth(false)],
        };
        By {
            pipes: [false, true].map(|blended| maker.surface(b.device, blended, false, 1)),
            many: Default::default(),
            one_sided: Default::default(),
            wire: Default::default(),
            maker,
            layout: own,
            bind: None,
        }
    }

    /// Bind the rows again, if what is bound is another now.
    fn bind(
        &mut self,
        device: &wgpu::Device,
        rows: &wgpu::Buffer,
        maps: Option<&crate::hd_material_gpu::HdMaterials>,
    ) -> bool {
        let bound = maps.map_or(0, |m| m.bound);
        if matches!(&self.bind, Some((b, _)) if *b == bound) {
            return false;
        }
        self.bind = Some((bound, bind(device, &self.layout, rows, maps)));
        true
    }
}

impl Models {
    pub fn new(b: &Build<'_>) -> Models {
        Models {
            by: Both::new(By::new(b)),
            mat_buf: storage(b.device, "model materials", 1024),
            inst_buf: instances(b.device, 4096),
            meshes: Vec::new(),
            far: Vec::new(),
            coarse: Vec::new(),
            balls: Vec::new(),
            places: Vec::new(),
            lamp_places: Vec::new(),
            near: Near::default(),
            sun: ChangeLog::default(),
            lamps: ChangeLog::default(),
            turns: Vec::new(),
            sun_rows: Vec::new(),
            sun_as: Vec::new(),
            sun_still: FastMap::default(),
            sun_stands: Vec::new(),
            sun_standing: 0,
            sun_restless: FastMap::default(),
            sun_clock: 0,
            kinds: Vec::new(),
            runs: Vec::new(),
            seen_plan: None,
            seen_runs: 0,
            seen_materials: None,
            key: 0,
            distance: 1.0,
            detail: 1.0,
            small: 0.0,
        }
    }

    fn near_key(&self, view: &View<'_>) -> NearOf {
        let [x, y, z] = view.cam.pos;
        NearOf {
            eye: [x, y, z, view.far],
            most: view.far * self.distance,
            tall: tall(view.size[1]) * self.detail,
            small: self.small * (view.cam.fov_y.to_radians() * 0.5).tan() / view.size[1] as f32,
            sides: view.sides,
            probe: view.probe,
            key: self.key,
        }
    }

    /// Whether the sun's map has `run`'s instances ([`ScenePass::draw_sun_casters`]).
    fn casts_sun(&self, run: &Run) -> bool {
        let mesh = self.meshes.get(run.model as usize);
        run.class != FADING && !run.opaque.is_empty() && mesh.is_some_and(Option::is_some)
    }

    /// Which instances are of the sun's standing map as they are now: asked
    /// again when the runs were laid out, for one may be gone that no
    /// instance was written for.
    fn sun_count(&mut self) {
        let mut stands = std::mem::take(&mut self.sun_stands);
        stands.fill(false);
        let mut n = 0;
        for run in self.runs.iter().filter(|r| self.casts_sun(r)) {
            for i in run.instances.start as usize..run.instances.end as usize {
                let held = self.sun_still.get(&self.sun_rows[i]) == Some(&self.sun_as[i]);
                stands[i] = held;
                n += usize::from(held);
            }
        }
        (self.sun_stands, self.sun_standing) = (stands, n);
    }

    /// Take instance `i` as `models` has it: its sphere, and where it was and
    /// is for the sun's map.
    fn place(&mut self, i: usize, models: &fio_app::models::Models) {
        self.kinds[i] = models.kinds[i];
        let ball = self
            .balls
            .get(self.kinds[i].model as usize)
            .copied()
            .unwrap_or_default();
        let now = placed(&models.instances[i].model, ball);
        let was = std::mem::replace(&mut self.places[i], now);
        let turn = turn_of(&models.instances[i].model, now[3]);
        let turned = std::mem::replace(&mut self.turns[i], turn) != turn;
        for sphere in [was, now] {
            self.sun.note(sphere.map(f32::to_bits));
        }
        // One that is drawn otherwise than it was has moved: it is restless
        // from now on, and no longer as the sun's standing map has it.
        let row = models.row_of(i);
        let drawn = drawn_as(self.kinds[i].model, &models.instances[i].model);
        let was_row = std::mem::replace(&mut self.sun_rows[i], row);
        let was_drawn = std::mem::replace(&mut self.sun_as[i], drawn);
        if was_row == row && was_drawn != drawn {
            self.sun_restless.insert(row, self.sun_clock);
        }
        let stands = self.sun_still.get(&row) == Some(&drawn);
        let stood = std::mem::replace(&mut self.sun_stands[i], stands);
        self.sun_standing = (self.sun_standing + usize::from(stands)) - usize::from(stood);
        // A body that rests is never quite still: the lamps hear of it when
        // it has gone further than a shadow shows.
        let known = self.lamp_places[i];
        let gone = (0..3).map(|k| (now[k] - known[k]).powi(2)).sum::<f32>();
        if turned || gone > STILL * STILL || now[3] != known[3] {
            for sphere in [known, now] {
                self.lamps.note(sphere.map(f32::to_bits));
            }
            self.lamp_places[i] = now;
        }
    }

    /// The runs whose rows fade (`fading`) or not; of each run its opaque
    /// groups (`opaque`), its clear ones (`clear`), or both.
    fn draw_runs(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &View<'_>,
        fading: bool,
        opaque: bool,
        clear: bool,
    ) {
        let by = self.by.of(view.hd);
        let Some((_, rows)) = &by.bind else {
            return;
        };
        // (The fading rows are drawn after the sky.)
        let samples = if fading { 1 } else { view.samples };
        let pipe = |blended: usize, one_sided: bool| {
            let make = || {
                let device = crate::later::Device::new(view.device);
                by.maker.surface(&device, blended == 1, one_sided, samples)
            };
            match (one_sided, samples) {
                (true, n) => by.one_sided[usize::from(n > 1)][blended].get_or_init(make),
                (false, 1) => &by.pipes[blended],
                (false, _) => by.many[blended].get_or_init(make),
            }
        };
        let of = self.near_key(view);
        let Some(near) = self.near.views.iter().find(|n| n.of == of) else {
            return;
        };
        let mut bound: Option<(usize, bool)> = None;
        // Wireframe: one pipeline for every group, writing depth.
        let wire = (view.display == Display::Wireframe).then(|| {
            let entry = if view.hd {
                "model_wire_fs_hd"
            } else {
                "model_wire_fs"
            };
            by.wire[usize::from(samples > 1)].get_or_init(|| {
                let device = crate::later::Device::new(view.device);
                by.maker
                    .pipe(&device, entry, false, false, true, false, samples)
            })
        });
        pass.set_bind_group(3, rows, &[]);
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        for (run, ranges) in self.runs.iter().zip(&near.runs) {
            if (run.class == FADING) != fading {
                continue;
            }
            let Some(Some(whole)) = self.meshes.get(run.model as usize) else {
                continue;
            };
            for (level, ranges) in ranges.iter().enumerate() {
                if ranges.is_empty() {
                    continue;
                }
                // The shape for this far off, and the run's groups in it.
                // (One is chosen only where the model has it.)
                let far = level
                    .checked_sub(1)
                    .and_then(|l| self.far.get(run.model as usize)?[l].as_ref());
                let (buf, groups) = match far {
                    None => (whole, [run.opaque.clone(), run.clear.clone()]),
                    Some(f) => (&f.buf, [f.of(&run.opaque), f.of(&run.clear)]),
                };
                pass.set_vertex_buffer(0, buf.slice(..));
                // Opaque groups, then the clear ones blended over them (a
                // fading row: everything blended).
                for (range, blended, wanted) in
                    [(&groups[0], fading, opaque), (&groups[1], true, clear)]
                {
                    if !wanted || range.is_empty() {
                        continue;
                    }
                    let p = (usize::from(blended), run.one_sided);
                    if bound != Some(p) {
                        pass.set_pipeline(wire.unwrap_or_else(|| pipe(p.0, p.1)));
                        bound = Some(p);
                    }
                    for n in &near.ranges[level][ranges.clone()] {
                        pass.draw_list(range.clone(), n.clone());
                    }
                }
            }
        }
    }
}

/// A sphere (centre, radius) about a model's vertices, in its own space.
fn ball_of(v: &[fio_app::model_obj::ModelVertex]) -> [f32; 4] {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in v.iter().map(|v| v.pos) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let c: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
    let r2 = v
        .iter()
        .map(|v| (0..3).map(|k| (v.pos[k] - c[k]).powi(2)).sum::<f32>())
        .fold(0.0, f32::max);
    [c[0], c[1], c[2], r2.sqrt()]
}

/// A model's sphere `ball` where the matrix `m` places it.
fn placed(m: &[[f32; 4]; 4], ball: [f32; 4]) -> [f32; 4] {
    let at = |k: usize| m[0][k] * ball[0] + m[1][k] * ball[1] + m[2][k] * ball[2] + m[3][k];
    // The most the matrix can stretch it (its columns' lengths, summed
    // in squares: never less than the true stretch).
    let grow = (0..3)
        .map(|c| (0..3).map(|k| m[c][k] * m[c][k]).sum::<f32>())
        .sum::<f32>()
        .sqrt();
    [at(0), at(1), at(2), ball[3] * grow]
}

/// The parts of `instances` whose sphere (`places`) has anything within the
/// view distance `eye[3]` of the camera and may show (`see`: not behind the
/// camera or off to a side), less those `leave` names, onto `out`: by the
/// shape each is drawn with, which is the one of the last of `far` (so many
/// of its radii) it is beyond, or the whole model.
fn near_runs(
    places: &[[f32; 4]],
    instances: Range<u32>,
    eye: [f32; 4],
    far: [f32; FAR.len()],
    see: impl Fn(&[f32; 4]) -> bool,
    leave: impl Fn(u32) -> bool,
    out: &mut [Vec<Range<u32>>; LEVELS],
) {
    let first = out.each_ref().map(Vec::len);
    for i in instances {
        let b = &places[i as usize];
        let d = (0..3).map(|k| (b[k] - eye[k]).powi(2)).sum::<f32>().sqrt();
        if d - b[3] > eye[3] || !see(b) || leave(i) {
            continue;
        }
        let level = far
            .iter()
            .rposition(|from| d > from * b[3])
            .map_or(0, |l| l + 1);
        let out = &mut out[level];
        match out[first[level]..].last_mut() {
            Some(r) if r.end == i => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
}

/// `v`, a model's triangles, with every corner moved to the first met in its
/// cell, of `cells` to the radius of `ball`; without the triangles that have
/// two corners in one cell then, or that are another's again. And for every
/// `n`, how many of the first `n` triangles are kept ([`FarMesh::kept`]).
/// Each corner keeps its normal, texture place and group.
fn far_of(
    v: &[fio_app::model_obj::ModelVertex],
    ball: [f32; 4],
    cells: f32,
) -> (Vec<fio_app::model_obj::ModelVertex>, Vec<u32>) {
    let size = (ball[3] / cells).max(1e-6);
    let cell = |p: [f32; 3]| p.map(|x| (x / size).floor() as i32);
    let mut first: FastMap<[i32; 3], [f32; 3]> = FastMap::default();
    let mut seen: FastSet<([[i32; 3]; 3], u32)> = FastSet::default();
    let mut out = Vec::new();
    let mut kept = Vec::with_capacity(v.len() / 3 + 1);
    kept.push(0);
    for tri in v.chunks_exact(3) {
        let c = [cell(tri[0].pos), cell(tri[1].pos), cell(tri[2].pos)];
        if c[0] != c[1] && c[1] != c[2] && c[0] != c[2] {
            // The same three cells the same way round are one triangle.
            let k = (0..3).min_by_key(|&k| c[k]).expect("three");
            let turned = [c[k], c[(k + 1) % 3], c[(k + 2) % 3]];
            if seen.insert((turned, tri[0].group)) {
                for (corner, c) in tri.iter().zip(c) {
                    let pos = *first.entry(c).or_insert(corner.pos);
                    out.push(fio_app::model_obj::ModelVertex { pos, ..*corner });
                }
            }
        }
        kept.push((out.len() / 3) as u32);
    }
    (out, kept)
}

impl ScenePass for Models {
    fn name(&self) -> &'static str {
        "models"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.by.set_advanced(b.map(By::new));
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let distance = s.scene.graphics.get(fio_app::graphics::Knob::ModelDistance) / 100.0;
        let detail = s.scene.graphics.get(fio_app::graphics::Knob::ModelDetail) / 100.0;
        let small = s.scene.graphics.get(fio_app::graphics::Knob::SmallObjects);
        if [self.distance, self.detail, self.small] != [distance, detail, small] {
            (self.distance, self.detail, self.small) = (distance, detail, small);
            self.key += 1;
        }
        let Some(models) = s.scene.models.as_mut() else {
            return;
        };
        self.sun_clock += 1;
        // Models loaded since: uploaded once each. (Runs come with them.)
        let runs = if self.seen_plan == Some(models.plan_version)
            && self.seen_runs == models.runs_version
        {
            &[][..]
        } else {
            &models.runs[..]
        };
        for run in runs {
            let id = run.model as usize;
            if self.meshes.len() <= id {
                self.meshes.resize_with(id + 1, || None);
            }
            if self.meshes[id].is_some() {
                continue;
            }
            if let Some(v) = models.cache.take_vertices(run.model) {
                let data: &[u8] = bytemuck::cast_slice(&v);
                let buf = s.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("model"),
                    size: data.len() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                s.queue.write_buffer(&buf, 0, data);
                s.uploaded += data.len();
                self.meshes[id] = Some(buf);
                self.balls.resize(self.meshes.len(), [0.0; 4]);
                self.balls[id] = ball_of(&v);
                // What it is drawn with from far off: kept where it is less
                // than half of what the shape before it has.
                self.far.resize_with(self.meshes.len(), Default::default);
                let (ball, mut before) = (self.balls[id], v.len());
                let mut upload = |far: &[fio_app::model_obj::ModelVertex], kept: Vec<u32>| {
                    let data: &[u8] = bytemuck::cast_slice(far);
                    let buf = s.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("model, far"),
                        size: data.len() as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    s.queue.write_buffer(&buf, 0, data);
                    s.uploaded += data.len();
                    FarMesh { buf, kept }
                };
                let mut last = None;
                self.far[id] = FAR.map(|(_, cells)| {
                    if cells == FAR[0].1 && v.len() < BIG {
                        return None;
                    }
                    let (far, kept) = far_of(&v, ball, cells);
                    if !worth(far.len(), before) {
                        return None;
                    }
                    before = far.len();
                    let shape = upload(&far, kept.clone());
                    last = Some((far, kept));
                    Some(shape)
                });
                // (Of the last of those, which is quicker than of the whole.)
                let (from, those) = match &last {
                    Some((far, kept)) => (far.as_slice(), Some(kept)),
                    None => (v.as_slice(), None),
                };
                let (far, mut kept) = far_of(from, ball, COARSE);
                if let Some(those) = those {
                    kept = those.iter().map(|n| kept[*n as usize]).collect();
                }
                self.coarse.resize_with(self.meshes.len(), Default::default);
                self.coarse[id] = worth(far.len(), before).then(|| upload(&far, kept));
                self.key += 1;
            }
        }
        if self.seen_materials != Some(models.materials_version) {
            self.seen_materials = Some(models.materials_version);
            let data: &[u8] = bytemuck::cast_slice(&models.materials);
            if data.len() as u64 > self.mat_buf.size() {
                self.mat_buf = storage(
                    s.device,
                    "model materials",
                    (data.len() as u64).next_power_of_two(),
                );
                self.by.classic_mut().bind = None;
                self.by
                    .advanced_mut()
                    .into_iter()
                    .for_each(|a| a.bind = None);
            }
            if !data.is_empty() {
                s.queue.write_buffer(&self.mat_buf, 0, data);
                s.uploaded += data.len();
            }
            self.key += 1;
        }
        // Bound again when the rows' buffer or the material maps' textures
        // were made again.
        let mut again = self.by.classic_mut().bind(s.device, &self.mat_buf, None);
        if let Some(a) = self.by.advanced_mut() {
            again |= a.bind(s.device, &self.mat_buf, s.materials);
        }
        self.key += u64::from(again);
        let size = std::mem::size_of::<ModelInstance>();
        if self.seen_plan != Some(models.plan_version) {
            // The runs were re-made: every instance.
            self.seen_plan = Some(models.plan_version);
            self.runs.clone_from(&models.runs);
            self.seen_runs = models.runs_version;
            self.kinds.clear();
            self.kinds.resize(models.instances.len(), Kind::default());
            self.places.clear();
            self.places.resize(models.instances.len(), [0.0; 4]);
            self.lamp_places.clear();
            self.lamp_places.resize(models.instances.len(), [0.0; 4]);
            self.turns.clear();
            self.turns.resize(models.instances.len(), 0);
            self.sun_rows.clear();
            self.sun_rows.resize(models.instances.len(), u32::MAX);
            self.sun_as.clear();
            self.sun_as.resize(models.instances.len(), 0);
            self.sun_stands.clear();
            self.sun_stands.resize(models.instances.len(), false);
            self.sun_standing = 0;
            for i in 0..models.instances.len() {
                self.place(i, models);
            }
            self.sun_count();
            self.sun.all();
            self.lamps.all();
            let data: &[u8] = bytemuck::cast_slice(&models.instances);
            if data.len() as u64 > self.inst_buf.size() {
                self.inst_buf = instances(s.device, (data.len() as u64).next_power_of_two());
            }
            if !data.is_empty() {
                s.queue.write_buffer(&self.inst_buf, 0, data);
                s.uploaded += data.len();
            }
            models.dirty.clear();
            self.key += 1;
        } else if self.seen_runs != models.runs_version || !models.dirty.is_empty() {
            let laid = self.seen_runs != models.runs_version;
            if laid {
                self.seen_runs = models.runs_version;
                self.runs.clone_from(&models.runs);
                self.kinds.resize(models.instances.len(), Kind::default());
                self.places.resize(models.instances.len(), [0.0; 4]);
                self.lamp_places.resize(models.instances.len(), [0.0; 4]);
                self.turns.resize(models.instances.len(), 0);
                self.sun_rows.resize(models.instances.len(), u32::MAX);
                self.sun_as.resize(models.instances.len(), 0);
                self.sun_stands.resize(models.instances.len(), false);
                // (What left a run casts no more, and is in no list.)
                self.sun.all();
                self.lamps.all();
            }
            let need = (models.instances.len() * size) as u64;
            if need > self.inst_buf.size() {
                self.inst_buf = instances(s.device, need.next_power_of_two());
                models.dirty.clear();
                models.dirty.extend(0..models.instances.len() as u32);
            }
            // Only the instances rewritten, in coalesced ranges.
            let mut dirty = std::mem::take(&mut models.dirty);
            dirty.sort_unstable();
            dirty.dedup();
            for &k in &dirty {
                self.place(k as usize, models);
            }
            // (One may be gone that no instance was written for.)
            if laid {
                self.sun_count();
            }
            let mut i = 0;
            while i < dirty.len() {
                let mut j = i + 1;
                while j < dirty.len() && dirty[j] - dirty[j - 1] <= NEXT_TO {
                    j += 1;
                }
                let (a, b) = (dirty[i] as usize, dirty[j - 1] as usize + 1);
                let data: &[u8] = bytemuck::cast_slice(&models.instances[a..b]);
                s.queue
                    .write_buffer(&self.inst_buf, (a * size) as u64, data);
                s.uploaded += data.len();
                i = j;
            }
            dirty.clear();
            models.dirty = dirty;
            self.sun.trim(0);
            self.lamps.trim(0);
            self.key += 1;
        }
    }

    /// What of each run is in view and within the view distance, once for the
    /// stages the view is drawn in; kept while the camera and every instance
    /// stand. (The shadow maps are drawn from all of them.)
    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        let of = self.near_key(view);
        let views = &mut self.near.views;
        views.retain(|n| n.of.key == of.key);
        if views.iter().any(|n| n.of == of) {
            return;
        }
        if views.len() == NEAR_VIEWS {
            views.remove(0);
        }
        let see = of.sides.see_ball();
        let mut near = NearView {
            of,
            runs: Vec::with_capacity(self.runs.len()),
            ranges: Default::default(),
        };
        for run in &self.runs {
            let first = near.ranges.each_ref().map(Vec::len);
            if !(view.probe && run.class == EDITOR) {
                // (Too far, or too small to be seen: none that someone meets
                // or takes.)
                let spare = |i: u32| {
                    let b = &self.places[i as usize];
                    let d = (0..3).map(|k| (b[k] - of.eye[k]).powi(2)).sum::<f32>().sqrt();
                    d - b[3] > of.most || b[3] < of.small * d
                };
                let less = (of.most < of.eye[3] || of.small > 0.0) && run.class != EDITOR;
                let leave = |i: u32| {
                    let kind = self.kinds[i as usize];
                    (view.probe && kind.monster) || (less && !kind.keep && spare(i))
                };
                // The far shapes this model has. (Rows that fade are drawn in
                // their order, each over the last: with the whole model.)
                let has = self.far.get(run.model as usize);
                let has = has.filter(|_| run.class != FADING && far_models());
                let far = std::array::from_fn(|l| match has.and_then(|f| f[l].as_ref()) {
                    Some(_) => FAR[l].0 * of.tall,
                    None => f32::INFINITY,
                });
                near_runs(
                    &self.places,
                    run.instances.clone(),
                    of.eye,
                    far,
                    &see,
                    leave,
                    &mut near.ranges,
                );
            }
            near.runs
                .push(std::array::from_fn(|l| first[l]..near.ranges[l].len()));
        }
        views.push(near);
    }

    fn key(&self) -> u64 {
        self.key
    }

    /// The opaque groups of every row that does not fade, as Python's sun
    /// map draws the models that cast (`_kept_shadow_models`): each with the
    /// shape whose cells ([`FAR`]) are within a texel of the map, and none
    /// that is smaller than one. (Whole, a furnished office is 30 million
    /// triangles, for a chair of 20 texels.)
    fn draw_sun_casters(&self, pass: &mut wgpu::RenderPass<'_>, texel: f32, which: SunCasters) {
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        let wanted = |i: u32| match which {
            SunCasters::All => true,
            SunCasters::Standing => self.sun_stands[i as usize],
            SunCasters::Moving => !self.sun_stands[i as usize],
        };
        for run in self
            .runs
            .iter()
            .filter(|r| r.class != FADING && !r.opaque.is_empty())
        {
            let Some(Some(whole)) = self.meshes.get(run.model as usize) else {
                continue;
            };
            // The shapes it has, the simplest first.
            let shapes = far_models().then(|| {
                let id = run.model as usize;
                let coarse = self.coarse.get(id).and_then(Option::as_ref);
                let mut out: Vec<_> = coarse.map(|f| (COARSE, f)).into_iter().collect();
                for l in (0..FAR.len()).rev() {
                    let far = self.far.get(id).and_then(|f| f[l].as_ref());
                    out.extend(far.map(|f| (FAR[l].1, f)));
                }
                out
            });
            // Which of them; past the last, the whole. (None: too small to show.)
            let level = |i: u32| {
                if !wanted(i) {
                    return None;
                }
                let Some(shapes) = &shapes else { return Some(0) };
                let r = self.places[i as usize][3];
                let fits = |s: &(f32, &FarMesh)| r < s.0 * texel;
                (2.0 * r >= texel)
                    .then(|| shapes.iter().position(fits).unwrap_or(shapes.len()))
            };
            let mut next = run.instances.start;
            while next < run.instances.end {
                let (first, of) = (next, level(next));
                next = (first + 1..run.instances.end)
                    .find(|i| level(*i) != of)
                    .unwrap_or(run.instances.end);
                let Some(of) = of else { continue };
                let shape = shapes.as_ref().and_then(|s| s.get(of));
                let (buf, vertices) = match shape {
                    Some((_, f)) => (&f.buf, f.of(&run.opaque)),
                    None => (whole, run.opaque.clone()),
                };
                if !vertices.is_empty() {
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw_list(vertices, first..next);
                }
            }
        }
    }

    fn sun_casters(&self) -> usize {
        let drawn = |r: &&Run| {
            let mesh = self.meshes.get(r.model as usize);
            r.class != FADING && !r.opaque.is_empty() && mesh.is_some_and(Option::is_some)
        };
        let runs = self.runs.iter().filter(drawn);
        runs.map(|r| r.instances.len()).sum()
    }

    fn sun_casters_key(&self) -> u64 {
        self.sun.version()
    }

    fn sun_restless(&self) -> (bool, bool) {
        let stand = self.sun_standing == self.sun_still.len();
        (!self.sun_restless.is_empty(), stand)
    }

    fn sun_settle(&mut self, standing: bool) {
        let was = std::mem::take(&mut self.sun_still);
        let mut still = FastMap::default();
        if standing {
            let mut restless = std::mem::take(&mut self.sun_restless);
            let now = self.sun_clock;
            for run in self.runs.iter().filter(|r| self.casts_sun(r)) {
                for i in run.instances.start as usize..run.instances.end as usize {
                    let row = self.sun_rows[i];
                    // (Two of one row: neither can be told from the other.)
                    if row != u32::MAX && still.insert(row, self.sun_as[i]).is_some() {
                        restless.insert(row, now);
                    }
                }
            }
            // What the map held and is gone, or is otherwise now, has moved:
            // a pickup taken. Much of it at once is another world, of which
            // nothing is known.
            let gone = |(row, drawn): &(&u32, &u64)| still.get(*row) != Some(*drawn);
            let gone: Vec<u32> = was.iter().filter(gone).map(|(row, _)| *row).collect();
            if gone.len() * 4 > was.len().max(SUN_MANY) {
                restless.clear();
            } else {
                restless.extend(gone.into_iter().map(|row| (row, now)));
            }
            // Many are restless: those that have long lain still stand again
            // (a crate that was knocked over once).
            if restless.len() > SUN_MANY {
                restless.retain(|_, at| now - *at <= SUN_IDLE);
            }
            still.retain(|row, _| !restless.contains_key(row));
            self.sun_restless = restless;
        }
        self.sun_still = still;
        self.sun_count();
    }

    fn sun_casters_moved(&self, since: u64, frame: &[f32; 16]) -> bool {
        self.sun.since(since).is_none_or(|spheres| {
            spheres.iter().any(|s| {
                let [x, y, z, r] = s.map(f32::from_bits);
                super::sun_map::reaches(frame, [x, y, z], [r; 3])
            })
        })
    }

    fn lamp_casters_key(&self) -> u64 {
        self.lamps.version()
    }

    fn lamp_casters_moved(&self, since: u64, at: [f32; 3], far: f32) -> bool {
        self.lamps.since(since).is_none_or(|spheres| {
            spheres
                .iter()
                .any(|s| within(s.map(f32::from_bits), at, far))
        })
    }

    /// Every instance in the lamp's reach of the runs that cast: not a fading
    /// row's, nor the editor's own models'.
    fn lamp_casters(&self, at: [f32; 3], far: f32, texel: f32, out: &mut Vec<LampCaster>) {
        for (r, run) in self.runs.iter().enumerate() {
            let mesh = self.meshes.get(run.model as usize);
            if run.class != fio_app::models::OPAQUE
                || run.opaque.is_empty()
                || !mesh.is_some_and(Option::is_some)
            {
                continue;
            }
            for i in run.instances.clone() {
                let place = self.lamp_places[i as usize];
                if within(place, at, far) && !speck(place, at, texel) {
                    out.push(LampCaster {
                        model: run.model,
                        place: place.map(f32::to_bits),
                        turn: self.turns[i as usize],
                        run: r as u32,
                        instance: i,
                        restless: self
                            .sun_restless
                            .contains_key(&self.sun_rows[i as usize]),
                    });
                }
            }
        }
    }

    fn draw_lamp_casters(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        casters: &[LampCaster],
        lamp: [f32; 3],
    ) {
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        for of in casters.chunk_by(|a, b| a.run == b.run) {
            let run = &self.runs[of[0].run as usize];
            let Some(Some(whole)) = self.meshes.get(run.model as usize) else {
                continue;
            };
            // Each with the shape for how far it is from the lamp, as a view
            // from there would have it ([`FAR`]): a lamp that reaches far
            // has most of its casters far off, and its map is drawn again
            // whenever one of them moves.
            let far = self.far.get(run.model as usize).filter(|_| far_models());
            let level = |c: &LampCaster| {
                let b = c.place.map(f32::from_bits);
                let d = (0..3).map(|k| (b[k] - lamp[k]).powi(2)).sum::<f32>().sqrt();
                let has = |l: usize| far.is_some_and(|f| f[l].is_some());
                let beyond = |l: &usize| has(*l) && d > FAR[*l].0 * b[3];
                (0..FAR.len()).rev().find(beyond).map_or(0, |l| l + 1)
            };
            for next in of.chunk_by(|a, b| a.instance + 1 == b.instance && level(a) == level(b)) {
                let shape = level(&next[0]).checked_sub(1);
                let shape = shape.and_then(|l| far.and_then(|f| f[l].as_ref()));
                let (buf, vertices) = match shape {
                    Some(f) => (&f.buf, f.of(&run.opaque)),
                    None => (whole, run.opaque.clone()),
                };
                if vertices.is_empty() {
                    continue;
                }
                pass.set_vertex_buffer(0, buf.slice(..));
                let first = next[0].instance;
                pass.draw_list(vertices, first..first + next.len() as u32);
            }
        }
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Opaque, Stage::Decals]
    }

    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        if self.runs.is_empty() {
            return;
        }
        let fading = stage == Stage::Decals;
        // Advanced's opaque groups of the standing rows were drawn in the
        // world's pass (`draw_surfaces`); their clear ones are drawn here.
        let opaque = fading || !view.hd || view.display == Display::Wireframe;
        self.draw_runs(pass, view, fading, opaque, true);
    }

    fn free_samples(&mut self) {
        for by in self.by.all_mut() {
            by.many = Default::default();
            by.one_sided[1] = Default::default();
            by.wire[1] = Default::default();
        }
    }

    fn draw_surfaces(&self, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        if self.runs.is_empty() {
            return;
        }
        self.draw_runs(pass, view, false, true, false);
    }
}

/// Whether a lamp at `at` that reaches `far` lights any of the ball.
fn within([x, y, z, r]: [f32; 4], at: [f32; 3], far: f32) -> bool {
    let d = [x - at[0], y - at[1], z - at[2]];
    r > 0.0 && d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < (far + r) * (far + r)
}

/// Whether a ball is under a texel across in the map of a lamp at `at`.
fn speck([x, y, z, r]: [f32; 4], at: [f32; 3], texel: f32) -> bool {
    let d = [x - at[0], y - at[1], z - at[2]];
    let away = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    2.0 * r < away * texel
}

/// How far a model may go, in world units, before the lamps' maps are told:
/// a body at rest moves by thousandths of a unit each tick.
const STILL: f32 = 0.05;

/// A thing smaller than this (its ball's radius) keeps its shadow in the
/// lamps' maps as it turns where it stands: a tape reel or a clock's hand
/// would have six faces drawn again each frame for no change to be seen.
const SMALL: f32 = 12.0;

/// More rows than this that have moved before: those that have not for
/// [`SUN_IDLE`] frames are let stand again when the standing map is drawn.
const SUN_MANY: usize = 64;
const SUN_IDLE: u64 = 600;

/// What the sun's map draws of an instance, as one number: its model and
/// where it is.
fn drawn_as(model: u32, m: &[[f32; 4]; 4]) -> u64 {
    m.iter().flatten().fold(u64::from(model) + 1, |h, v| {
        (h.rotate_left(5) ^ u64::from(v.to_bits())).wrapping_mul(0x517C_C1B7_2722_0A95)
    })
}

/// How a model is turned, as one number to tell it from another turn.
fn turn_of(m: &[[f32; 4]; 4], radius: f32) -> u32 {
    if radius < SMALL {
        return 0;
    }
    m[..3].iter().flat_map(|c| &c[..3]).fold(0u32, |h, v| {
        (h.rotate_left(5) ^ v.to_bits()).wrapping_mul(0x9E37_79B9)
    })
}

const SHADER: &str = r#"
// ---- The model pass (passes/models.rs) ----
struct ModelMat {
    colour: vec4<f32>,      // rgb colour (tinted) or tint; a: the group's opacity
    emissive: vec4<f32>,    // Classic's emission
    hd_emissive: vec4<f32>, // Advanced's; w: the group has its own surface
    surface: vec4<f32>,     // its roughness, metalness
    tex: u32,
    textured: u32,
    solid: u32,             // its colour where nothing is textured (Solid Lit)
    pad1: u32,
};
@group(3) @binding(0) var<storage, read> model_mats: array<ModelMat>;
struct MO {
    @builtin(position) pos: vec4<f32>,
    @location(0) n: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) wp: vec3<f32>,
    @location(3) @interpolate(flat) mat: u32,
    @location(4) @interpolate(flat) alpha: f32,
    // The group's texture's slot (`tex_slot` is read in the vertex stage).
    @location(5) @interpolate(flat) tex: u32,
    @location(6) @interpolate(flat) pick: vec4<f32>,
    // Its texture's material maps (`mat_row`), Advanced only.
    @location(7) @interpolate(flat) maps: vec4<f32>,
};
@vertex fn model_vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) uv: vec2<f32>,
                    @location(3) group: u32,
                    @location(4) m0: vec4<f32>, @location(5) m1: vec4<f32>, @location(6) m2: vec4<f32>,
                    @location(7) m3: vec4<f32>, @location(8) n0: vec4<f32>, @location(9) n1: vec4<f32>,
                    @location(10) n2: vec4<f32>, @location(11) mat: vec2<u32>,
                    @location(12) pick: vec4<f32>) -> MO {
    var o: MO;
    let wp = (mat4x4<f32>(m0, m1, m2, m3) * vec4<f32>(p, 1.0)).xyz;
    o.pos = clip_of(wp);
    o.wp = wp;
    o.n = normalize(mat3x3<f32>(n0.xyz, n1.xyz, n2.xyz) * n);
    // OBJ's v is up and Python flips its images for GL; the texture
    // arrays hold them top row first.
    o.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    o.mat = mat.x + (group & mat.y);
    o.alpha = n0.w;
    let picture = model_mats[o.mat].tex;
    o.tex = tex_slot(picture);
    o.uv += tex_scroll(picture);
    o.pick = pick;
    o.maps = vec4<f32>(0.0, 0.0, -1.0, 0.0);
//#advanced
    if (model_mats[o.mat].textured == 1u) { o.maps = mat_row(model_mats[o.mat].tex); }
//#both
    return o;
}
// The lamps and light volumes of `fs` (lit.frag / textured.frag's loop)
// on a surface of colour 1: the caller multiplies by its base.
fn model_lamps(cell_in: Cell, wp: vec3<f32>, norm: vec3<f32>, cookie_px: f32) -> vec3<f32> {
    var cell = cell_in;
    var r = vec3<f32>(0.0);
    for (var word = 0u; word < LIGHT_WORDS; word++) {
      var bits = cell[word >> 2u][word & 3u];
      while (bits != 0u) {
        let k = i32(word * 32u + firstTrailingBit(bits));
        bits = bits & (bits - 1u);
        if (sun_instead(k)) { continue; }
        let a = lights.l[6 * k];
        let b = lights.l[6 * k + 1];
        let shape = lights.l[6 * k + 3];
        let fit = lights.l[6 * k + 4];
        var to = light_from(k, wp);
        var colour = b.rgb * cookie_tint(k, wp, cookie_px) * source_fade(k, to);
        if (shape.w > 0.0) {
            let off = volume_off(k, wp);
            let past = clamp((off - fit.xyz) / 16.0, vec3<f32>(0.0), vec3<f32>(1.0));
            let inside = 1.0 - past * past * (3.0 - 2.0 * past);
            var fall = inside.x * inside.y * inside.z;
            if (fall <= 0.0) { continue; }
            if (shape.w < 1.5) {
                let p = min(off / fit.xyz, vec3<f32>(1.0));
                let left = clamp(1.0 - dot(p, p) / 3.0, 0.0, 1.0);
                fall = fall * left * left;
            }
            colour = colour * fall;
            let sd = length(to);
            to = select(vec3<f32>(0.0, 0.001, 0.0), to * (0.001 / sd), sd > 0.0);
        }
        let d2 = dot(to, to);
        if (d2 < fit.w) {
            let d = sqrt(d2);
            let diff = max(dot(norm, to / max(d, 1e-6)), 0.0);
            var att = 1.0 - d / b.w;
            att = att * att;
            // Its shadow, as on the brushes (`shade_classic`).
            var lit = 1.0;
            let si = shadow_slot(k);
            if (si >= 0 && diff > 0.0 && (shadow.edges.z > 0.5 || any(colour != vec3<f32>(0.0)))) { lit = cookie_lit(k, 1.0 - point_shadow(si, a.xyz - wp, b.w, diff)); }
            r += lit * diff * colour * a.w * att;
        }
      }
    }
    return r;
}
// The group's surface colour and opacity (texel x tint, or its colour),
// or a negative opacity where the texel is cut out (alpha under 0.1).
fn model_base(i: MO, m: ModelMat, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let t = texel(uv, i.tex, dx, dy);
    if (m.textured == 1u && u.up.w > 0.5) {
        return vec4<f32>(unpack4x8unorm(m.solid).rgb, m.colour.a * i.alpha);
    }
    if (m.textured == 1u) {
        if (t.a < 0.1) { return vec4<f32>(0.0, 0.0, 0.0, -1.0); }
        return vec4<f32>(t.rgb * m.colour.rgb, t.a * m.colour.a * i.alpha);
    }
    return vec4<f32>(m.colour.rgb, m.colour.a * i.alpha);
}
fn model_classic(i: MO, blended: bool) -> vec4<f32> {
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    var cell = cell_bits(i.wp);
    for (var k = 0u; k < LIGHT_ROWS; k++) { cell[k] = CELLS_OF(cell[k]); }
    let cookie_px = light_pixel(i.wp, false);
    let m = model_mats[i.mat];
    let s = model_base(i, m, i.uv, dx, dy);
    if (s.a < 0.0 || beyond(i.wp)) { discard; return vec4<f32>(0.0); }
    let base = mix(s.rgb, vec3<f32>(1.0, 0.55, 0.1), i.pick.a);
    var n = normalize(i.n);
    // What is seen through is thin: its far side is lit as its near one.
    if (blended && dot(n, u.cam.xyz - i.wp) < 0.0) { n = -n; }
    var r = (vec3<f32>(0.1) + u.ambient.xyz) * base;
    r += (classic_sun(i.wp, n) + model_lamps(cell, i.wp, n, cookie_px)) * base;
    r += m.emissive.rgb;
    return vec4<f32>(mix(r, u.fog_col.rgb, fog_amount(i.wp)), s.a);
}
// The Wireframe display: its lines coloured by their distance.
fn model_wire(i: MO) -> vec3<f32> {
    if (beyond(i.wp)) { discard; }
    return mix(wire_colour(i.wp), vec3<f32>(1.0, 0.55, 0.1), i.pick.a);
}
@fragment fn model_wire_fs(i: MO) -> @location(0) vec4<f32> { return vec4<f32>(model_wire(i), 1.0); }
@fragment fn model_wire_fs_hd(i: MO) -> @location(0) vec4<f32> { return vec4<f32>(display_to_scene(model_wire(i)), 1.0); }
@fragment fn model_fs(i: MO) -> @location(0) vec4<f32> { return model_classic(i, false); }
@fragment fn model_fs_blend(i: MO) -> @location(0) vec4<f32> { return model_classic(i, true); }
//#advanced
// Advanced: `_TEXTURED_MAIN` / `_LIT_MAIN`, then `fioShade` as `fs_hd`
// (no sky: the map's lamps and ambient, the environment's one colour for
// reflections, distance fog).
fn model_hd(i: MO, blended: bool) -> vec4<f32> {
    // (the texture LOD bias as a scale on the gradients, as in shade_hd)
    let dx = dpdx(i.uv) * mat_params.p.y;
    let dy = dpdy(i.uv) * mat_params.p.y;
    var cell = cell_bits(i.wp);
    for (var k = 0u; k < LIGHT_ROWS; k++) { cell[k] = CELLS_OF(cell[k]); }
    let cookie_px = light_pixel(i.wp, true);
    let to_eye = u.cam.xyz - i.wp;
    var ng = normalize(i.n);
    // A thin, two-sided surface seen from behind.
    if (dot(ng, to_eye) < 0.0) { ng = -ng; }
    // The surface's own axes of u and v, in world units per repeat, from
    // how the place and the coordinate change across the pixel; none, no
    // normal map and no relief.
    let px = dpdx(i.wp);
    let py = dpdy(i.wp);
    let det = dx.x * dy.y - dx.y * dy.x;
    var tu = vec3<f32>(0.0);
    var tv = vec3<f32>(0.0);
    if (abs(det) > 1e-16) {
        tu = (px * dy.y - py * dx.y) * (mat_params.p.y / det);
        tv = (py * dx.x - px * dy.x) * (mat_params.p.y / det);
    }
    // Its texture's material maps: parallax first, so the texture (and its
    // alpha test) is read where the maps are.
    let ms = hd_surface(i.uv, i.maps, tu, tv, ng, to_eye, dx, dy);
    let n = ms.n;
    // fioShade's spread of the normal across the pixel (taken here, while
    // every lane runs).
    let nx = dpdx(n);
    let ny = dpdy(n);
    let m = model_mats[i.mat];
    let s = model_base(i, m, ms.uv, dx, dy);
    if (s.a < 0.0 || beyond(i.wp)) { discard; return vec4<f32>(0.0); }
    let picked = mix(s.rgb, vec3<f32>(1.0, 0.55, 0.1), i.pick.a);
    var albedo: vec3<f32>;
    var emission = to_lin(m.hd_emissive.rgb) * EMISSIVE_GAIN;
    if (m.textured == 1u) {
        albedo = to_lin(picked);
        emission += albedo * ms.glow;
    } else {
        // An overbright colour is a light source.
        let over = max(picked.r, max(picked.g, picked.b));
        albedo = to_lin(picked / max(over, 1.0));
        if (over > 1.0) { emission += albedo * (over - 1.0) * EMISSIVE_GAIN; }
    }
    var rough = u.hd.w;
    var metal = u.hd_fog.w;
    // The maps say it for a texture that has them.
    if (i.maps.z >= 0.0) {
        rough = ms.rough;
        metal = ms.metal;
    } else if (m.hd_emissive.w > 0.5) {
        rough = m.surface.x;
        metal = m.surface.y;
    }
    let occlusion = ms.occlusion;
    // fioShade.
    let eye_dist = length(to_eye);
    let v = to_eye / max(eye_dist, 1e-4);
    rough = clamp(rough, 0.04, 1.0);
    let spread = min(2.0 * 0.25 * (dot(nx, nx) + dot(ny, ny)), 0.36);
    rough = sqrt(clamp(rough * rough + spread, 0.0, 1.0));
    let f0 = mix(vec3<f32>(0.04), albedo, metal);
    let diffuse = albedo * (1.0 - metal);
    let nov = max(dot(n, v), 1e-3);
    let open = sky_visible(i.wp, ng);
    var result = diffuse * (sky_light(n, open) + to_lin(vec3<f32>(0.1) + u.ambient.xyz)) * occlusion;
    let sf = surf(n, v, diffuse, f0, rough);
    result += sun_light(sf, i.wp, ng, occlusion);
    for (var word = 0u; word < LIGHT_WORDS; word++) {
      var bits = cell[word >> 2u][word & 3u];
      while (bits != 0u) {
        let k = i32(word * 32u + firstTrailingBit(bits));
        bits = bits & (bits - 1u);
        if (is_stand_in(k)) { continue; }
        let a = lights.l[6 * k];
        let shape = lights.l[6 * k + 3];
        let fit = lights.l[6 * k + 4];
        let lin = lights.l[6 * k + 5];
        let to = light_from(k, i.wp);
        var radiance: vec3<f32>;
        var l: vec3<f32>;
        if (shape.w > 0.0) {
            let off = volume_off(k, i.wp);
            let past = clamp((off - fit.xyz) / 16.0, vec3<f32>(0.0), vec3<f32>(1.0));
            let inside = 1.0 - past * past * (3.0 - 2.0 * past);
            var fade = inside.x * inside.y * inside.z;
            if (fade <= 0.0) { continue; }
            if (shape.w < 1.5) {
                let p = min(off / fit.xyz, vec3<f32>(1.0));
                let left = clamp(1.0 - dot(p, p) / 3.0, 0.0, 1.0);
                fade = fade * pow(left, 4.4);
            }
            let sd = length(to);
            l = select(vec3<f32>(0.0, 1.0, 0.0), to / sd, sd > 0.0);
            radiance = lin.rgb * fade * pow(source_fade(k, to), 2.2);
        } else {
            let d2 = dot(to, to);
            if (d2 >= fit.w) { continue; }
            let dist = sqrt(d2);
            l = to / dist;
            var att = 1.0 - dist / lights.l[6 * k + 1].w;
            att = att * att;
            radiance = lin.rgb * pow(max(a.w * att * source_fade(k, to), 0.0), 2.2) * to_lin(cookie_tint(k, i.wp, cookie_px));
        }
        if (dot(n, l) <= 0.0) { continue; }
        if (shadow.edges.z < 0.5 && all(radiance == vec3<f32>(0.0))) { continue; }
        // Its shadow, as on the brushes (`shade_hd`).
        var lit = 1.0;
        let si = shadow_slot(k);
        if (si >= 0) { lit = cookie_lit(k, 1.0 - point_shadow_hd(si, to, lights.l[6 * k + 1].w, max(dot(ng, l), 0.0))); }
        result += lit * fio_light(sf, l, radiance);
      }
    }
    // Reflections: only an opaque surface's own pass (uSurfaceMode 1)
    // takes the environment's light; a smooth one is the reflection
    // pass's.
    let solid = !blended && s.a >= 0.999;
    let traced = u.refl_fallback.w < 0.5 && solid && rough < 0.5;
    if (u.refl_fallback.w < 0.5) {
        if (solid && !traced) {
            result += env_seen(v, n, rough, open) * env_brdf(f0, rough, nov) * mix(1.0, occlusion, 0.7);
        }
    } else {
        result += env_seen(v, n, rough, open) * env_brdf(f0, rough, nov) * occlusion;
    }
    result += emission;
    result = haze(result, i.wp, v, eye_dist, open);
    result = mix(result, u.hd_fog.rgb, fog_amount(i.wp));
    // Alpha below 1 asks the reflection pass for this pixel and tells it
    // the surface's reflectance; the data (normal, sky light, roughness)
    // is what it traces from (fioShade's `outAlpha` / `FragData`).
    var a = 1.0;
    if (blended) {
        a = s.a;
    } else if (traced) {
        a = clamp(max(f0.r, max(f0.g, f0.b)), 0.02, 0.95);
    }
    hd_data = vec4<f32>(pack_normal(n), open, rough);
    return vec4<f32>(max(result, vec3<f32>(0.0)), a);
}
@fragment fn model_fs_hd(i: MO) -> HdOut {
    let c = model_hd(i, false);
    return HdOut(c, hd_data);
}
@fragment fn model_fs_hd_blend(i: MO) -> @location(0) vec4<f32> { return model_hd(i, true); }
"#;

#[allow(dead_code)]
const _: () = assert!(std::mem::size_of::<GpuMaterial>() == 80);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_wholly_past_the_view_distance_are_left_out() {
        // Scaled by two, along x: the ball (radius 5, centred 10 along) is
        // 20 along from its origin and 10 across at least.
        let at = |x: f32| {
            [
                [2.0, 0.0, 0.0, 0.0],
                [0.0, 2.0, 0.0, 0.0],
                [0.0, 0.0, 2.0, 0.0],
                [x, 0.0, 0.0, 1.0],
            ]
        };
        let ball = [10.0, 0.0, 0.0, 5.0];
        let places = [0.0, 100.0, 970.0, 985.0, 1200.0, 50.0].map(|x| placed(&at(x), ball));
        let eye = [0.0, 0.0, 0.0, 1000.0];
        const WHOLE: [f32; FAR.len()] = [f32::INFINITY; FAR.len()];
        let near = |instances, eye, leave: &dyn Fn(u32) -> bool| {
            let mut out: [Vec<Range<u32>>; LEVELS] = Default::default();
            near_runs(&places, instances, eye, WHOLE, |_| true, leave, &mut out);
            let [out, far @ ..] = out;
            assert!(far.iter().all(Vec::is_empty), "it has no far shape");
            out
        };
        let none = |_| false;
        assert_eq!(near(0..6, eye, &none), [0..4, 5..6]);
        assert_eq!(near(4..5, eye, &none), []);
        assert_eq!(near(4..5, [1100.0, 0.0, 0.0, 1000.0], &none), [4..5]);
        assert_eq!(near(0..6, eye, &|i| i == 1), [0..1, 2..4, 5..6]);
        // Nor is one drawn that is out of view, though it is near.
        let mut out: [Vec<Range<u32>>; LEVELS] = Default::default();
        near_runs(&places, 0..6, eye, WHOLE, |b| b[0] < 500.0, none, &mut out);
        assert_eq!(out[0], [0..2, 5..6]);
        // Each with the shape for how far off it is, in radii of its sphere
        // (17.3: `placed` allows for any turn): 20, 120, 990, 1,005 and 70
        // units; and with the whole model where it has not the shape for that.
        let shapes = |far| {
            let mut out: [Vec<Range<u32>>; LEVELS] = Default::default();
            near_runs(&places, 0..6, eye, far, |_| true, none, &mut out);
            out
        };
        let none = f32::INFINITY;
        assert_eq!(
            shapes([none, 5.0, 50.0]),
            [vec![0..1, 5..6], vec![], vec![1..2], vec![2..4]]
        );
        assert_eq!(
            shapes([2.0, 5.0, 50.0]),
            [vec![0..1], vec![5..6], vec![1..2], vec![2..4]]
        );
        assert_eq!(
            shapes([none, none, 50.0]),
            [vec![0..2, 5..6], vec![], vec![], vec![2..4]]
        );
        assert_eq!(
            shapes([none, 5.0, none]),
            [vec![0..1, 5..6], vec![], vec![1..4], vec![]]
        );
    }

    /// A big model has a simpler shape for a third or a thousand triangles
    /// less, a small one for half; a lower picture has it from nearer by.
    #[test]
    fn a_simpler_shape_is_had_where_it_saves_much() {
        assert!(worth(300, 600) && !worth(301, 600) && !worth(0, 600));
        assert!(worth(69_552, 99_981) && !worth(98_000, 99_981));
        assert_eq!(tall(1700), 1.0);
        assert!(tall(1080) < 0.64 && tall(2160) > 1.2);
        assert_eq!((tall(1), tall(100_000)), (0.25, 2.0));
    }

    #[test]
    fn a_far_shape_keeps_the_triangles_that_are_wider_than_a_cell() {
        use fio_app::model_obj::ModelVertex;
        let corner = |pos: [f32; 3], group: u32| ModelVertex {
            pos,
            normal: [0.0, 1.0, 0.0],
            uv: [pos[0], pos[2]],
            group,
        };
        let tri = |a: [f32; 3], b: [f32; 3], c: [f32; 3], group: u32| {
            [corner(a, group), corner(b, group), corner(c, group)]
        };
        // A wide one, a sliver inside one cell, the wide one again a little
        // off (the same cells), one of another group, and one of the same
        // cells the other way round.
        let v: Vec<ModelVertex> = [
            tri([0.1, 0.0, 0.1], [8.1, 0.0, 0.1], [0.1, 0.0, 8.1], 0),
            tri([0.1, 0.0, 0.1], [0.2, 0.0, 0.1], [0.1, 0.0, 0.2], 0),
            tri([0.3, 0.0, 0.3], [8.3, 0.0, 0.3], [0.3, 0.0, 8.3], 0),
            tri([0.3, 0.0, 0.3], [8.3, 0.0, 0.3], [0.3, 0.0, 8.3], 1),
            tri([0.3, 0.0, 0.3], [0.3, 0.0, 8.3], [8.3, 0.0, 0.3], 1),
        ]
        .concat();
        // Cells one unit wide.
        let (far, kept) = far_of(&v, [0.0, 0.0, 0.0, 16.0], 16.0);
        assert_eq!(kept, [0, 1, 1, 1, 2, 3]);
        assert_eq!(far.len(), 9);
        // Every corner where the first of its cell is, with what was its own.
        assert_eq!(far[..3], v[..3]);
        assert_eq!(far[3].pos, v[0].pos);
        assert_eq!((far[3].uv, far[3].group), (v[9].uv, 1));
        // The model's groups (vertices 0..9 and 9..15) are 0..3 and 3..9 of it.
        let of = |group: Range<u32>| {
            let at = |v: u32| kept[v as usize / 3] * 3;
            at(group.start)..at(group.end)
        };
        assert_eq!((of(0..9), of(9..15)), (0..3, 3..9));
    }
}
