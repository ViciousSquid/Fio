//! The model pass (`renderer/forward/passes.py::draw_models_instanced`,
//! Advanced's `hd_high/passes.py` the same with `fioShade`): every entity
//! row drawn as a model, instanced, one draw per run of a recipe and part
//! (its opaque groups, then its clear ones blended without depth writes),
//! double-sided as Python's (the cull face is off for models).
//!
//! The data is `fio_app::models` (made only when the entity table or a
//! model changed). Here, each frame: a model loaded since is uploaded once
//! (its own vertex buffer; the CPU copy is dropped), the materials when
//! they grew, and the instances -- all of them when the runs were re-made,
//! else only those rewritten (coalesced ranges). An idle frame uploads
//! nothing.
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

use super::{Build, ScenePass, Stage, Sync, View};
use fio_app::models::{GpuMaterial, ModelInstance, Run, EDITOR, FADING};

pub struct Models {
    /// [classic, hd] x [opaque (depth writes), blended (none)]; Advanced's
    /// opaque one writes the surfaces' data as well.
    pipes: [[wgpu::RenderPipeline; 2]; 2],
    mat_layout: wgpu::BindGroupLayout,
    mat_buf: wgpu::Buffer,
    mat_bind: wgpu::BindGroup,
    inst_buf: wgpu::Buffer,
    /// Per model id: its vertex buffer once uploaded.
    meshes: Vec<Option<wgpu::Buffer>>,
    /// And its wireframe for the 2D views: corners, edges, how many.
    wires: Vec<Option<(wgpu::Buffer, wgpu::Buffer, u32)>>,
    wire_pipe: wgpu::RenderPipeline,
    /// Each mesh's sphere ([`ball_of`]) and each instance's matrix: what is
    /// within the view distance ([`near_runs`]).
    balls: Vec<[f32; 4]>,
    places: Vec<[[f32; 4]; 4]>,
    /// The runs as last taken (a copy: the pass draws from it).
    runs: Vec<Run>,
    seen_plan: Option<u64>,
    seen_materials: Option<u64>,
    /// Bumped by every upload; the redraw key.
    key: u64,
}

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

fn bind(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buf: &wgpu::Buffer) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("model materials"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }],
    })
}

/// The models in the 2D views (`_draw_model_wireframe`): every edge a line
/// over the brushes, in Python's translucent cyan as it looks on the grid;
/// lines that cross do not add up.
fn wire_pipe(b: &Build<'_>) -> wgpu::RenderPipeline {
    use fio_editor::ViewKind;
    let [a, c, d] = ViewKind::ALL.map(|k| k.axes());
    let module = b.device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("model wires"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "struct V {{ cz: vec4<f32>, sg: vec4<f32> }};
@group(0) @binding(0) var<uniform> v: V;
@vertex fn vs(@location(0) p: vec3<f32>, @location(4) m0: vec4<f32>, @location(5) m1: vec4<f32>, @location(6) m2: vec4<f32>, @location(7) m3: vec4<f32>) -> @builtin(position) vec4<f32> {{
    let w = m0.xyz * p.x + m1.xyz * p.y + m2.xyz * p.z + m3.xyz;
    var q = vec2<f32>(w[{}], w[{}]);
    if (v.sg.w > 1.5) {{ q = vec2<f32>(w[{}], w[{}]); }} else if (v.sg.w > 0.5) {{ q = vec2<f32>(w[{}], w[{}]); }}
    let s = v.sg.xy * 0.5 + (q - v.cz.xy) * v.cz.z * vec2<f32>(1.0, v.cz.w) + 0.5;
    return vec4<f32>(s.x / v.sg.x * 2.0 - 1.0, 1.0 - s.y / v.sg.y * 2.0, 0.0, 1.0);
}}
@fragment fn fs() -> @location(0) vec4<f32> {{ return vec4<f32>(0.0, 0.47, 0.494, 1.0); }}",
                a.0, a.1, d.0, d.1, c.0, c.1
            )
            .into(),
        ),
    });
    let layout = b.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("model wires"),
        bind_group_layouts: &[Some(b.groups[0])],
        immediate_size: 0,
    });
    let max = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
    b.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("model wires"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &VERTEX_ATTRS[..1],
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ModelInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &INSTANCE_ATTRS[..4],
                }),
            ],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: b.scene_format, blend: Some(wgpu::BlendState { color: max, alpha: max }), write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::LineList, ..Default::default() },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl Models {
    pub fn new(b: &Build<'_>) -> Models {
        // The 3D prelude walks its cells' lights with subgroups where it
        // can (`CELLS_OF`); this shader does as the prelude does.
        let wgsl = if b.prelude.contains("subgroupOr(") {
            SHADER.replace("CELLS_OF(", "subgroupOr(")
        } else {
            SHADER.replace("CELLS_OF(", "(")
        };
        let module = b.module("models", &wgsl);
        let mat_layout = b.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model materials"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = b.layout("models", &[&mat_layout]);
        let pipe = |entry: &str, format: wgpu::TextureFormat, blended: bool, surface: bool| {
            b.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("models"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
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
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[
                        Some(wgpu::ColorTargetState {
                            format,
                            blend: blended.then_some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        }),
                        // Advanced's opaque rows: the surfaces' data too.
                        surface.then(|| crate::hd_post::DATA_FORMAT.into()),
                    ][..1 + usize::from(surface)],
                }),
                // Double-sided: an OBJ's winding is the asset's own.
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: Some(b.depth(!blended)),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let mat_buf = storage(b.device, "model materials", 1024);
        let mat_bind = bind(b.device, &mat_layout, &mat_buf);
        Models {
            pipes: [
                [pipe("model_fs", b.scene_format, false, false), pipe("model_fs_blend", b.scene_format, true, false)],
                // The opaque rows drawn in the world's pass (`draw_surfaces`).
                [pipe("model_fs_hd", b.hdr_format, false, true), pipe("model_fs_hd_blend", b.hdr_format, true, false)],
            ],
            mat_layout,
            mat_buf,
            mat_bind,
            inst_buf: instances(b.device, 4096),
            meshes: Vec::new(),
            wires: Vec::new(),
            wire_pipe: wire_pipe(b),
            balls: Vec::new(),
            places: Vec::new(),
            runs: Vec::new(),
            seen_plan: None,
            seen_materials: None,
            key: 0,
        }
    }

    /// The runs whose rows fade (`fading`) or not; of each run its opaque
    /// groups (`opaque`), its clear ones (`clear`), or both.
    fn draw_runs(&self, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>, fading: bool, opaque: bool, clear: bool) {
        let pipes = &self.pipes[usize::from(view.hd)];
        let [x, y, z] = view.cam.pos;
        let eye = [x, y, z, view.far];
        let mut bound: Option<usize> = None;
        pass.set_bind_group(3, &self.mat_bind, &[]);
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        for run in self.runs.iter().filter(|r| (r.class == FADING) == fading) {
            let Some(Some(buf)) = self.meshes.get(run.model as usize) else { continue };
            pass.set_vertex_buffer(0, buf.slice(..));
            // The instances within the view distance, in runs.
            let near = near_runs(&self.places, self.balls[run.model as usize], run.instances.clone(), eye);
            // Opaque groups, then the clear ones blended over them (a
            // fading row: everything blended).
            for (range, blended, wanted) in [(&run.opaque, fading, opaque), (&run.clear, true, clear)] {
                if !wanted || range.is_empty() {
                    continue;
                }
                let p = usize::from(blended);
                if bound != Some(p) {
                    pass.set_pipeline(&pipes[p]);
                    bound = Some(p);
                }
                for n in &near {
                    pass.draw(range.clone(), n.clone());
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
    let r2 = v.iter().map(|v| (0..3).map(|k| (v.pos[k] - c[k]).powi(2)).sum::<f32>()).fold(0.0, f32::max);
    [c[0], c[1], c[2], r2.sqrt()]
}

/// The parts of `instances` whose model (`ball`, placed by its matrix) has
/// anything within the view distance `eye[3]` of the camera.
fn near_runs(places: &[[[f32; 4]; 4]], ball: [f32; 4], instances: std::ops::Range<u32>, eye: [f32; 4]) -> Vec<std::ops::Range<u32>> {
    let mut out: Vec<std::ops::Range<u32>> = Vec::new();
    for i in instances {
        let m = &places[i as usize];
        let at = |k: usize| m[0][k] * ball[0] + m[1][k] * ball[1] + m[2][k] * ball[2] + m[3][k];
        // The most the matrix can stretch it (its columns' lengths, summed
        // in squares: never less than the true stretch).
        let grow = (0..3).map(|c| (0..3).map(|k| m[c][k] * m[c][k]).sum::<f32>()).sum::<f32>().sqrt();
        let d = (0..3).map(|k| (at(k) - eye[k]).powi(2)).sum::<f32>().sqrt();
        if d - ball[3] * grow > eye[3] {
            continue;
        }
        match out.last_mut() {
            Some(r) if r.end == i => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

impl ScenePass for Models {
    fn name(&self) -> &'static str {
        "models"
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let Some(models) = s.scene.models.as_mut() else { return };
        // Models loaded since: uploaded once each.
        for run in &models.runs {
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
                self.key += 1;
            }
        }
        // Their wireframes, for the 2D views.
        self.wires.resize_with(self.meshes.len(), || None);
        for (id, wire) in self.wires.iter_mut().enumerate().filter(|(_, w)| w.is_none()) {
            let Some(shape) = models.cache.shape(id as u32) else { continue };
            let mut buffer = |data: &[u8], usage: wgpu::BufferUsages| {
                let b = s.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("model wires"),
                    size: data.len().max(4) as u64,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                s.queue.write_buffer(&b, 0, data);
                s.uploaded += data.len();
                b
            };
            let points = buffer(bytemuck::cast_slice(&shape.points), wgpu::BufferUsages::VERTEX);
            let edges = buffer(bytemuck::cast_slice(&shape.edges), wgpu::BufferUsages::INDEX);
            *wire = Some((points, edges, shape.edges.len() as u32 * 2));
        }
        if self.seen_materials != Some(models.materials_version) {
            self.seen_materials = Some(models.materials_version);
            let data: &[u8] = bytemuck::cast_slice(&models.materials);
            if data.len() as u64 > self.mat_buf.size() {
                self.mat_buf = storage(s.device, "model materials", (data.len() as u64).next_power_of_two());
                self.mat_bind = bind(s.device, &self.mat_layout, &self.mat_buf);
            }
            if !data.is_empty() {
                s.queue.write_buffer(&self.mat_buf, 0, data);
                s.uploaded += data.len();
            }
            self.key += 1;
        }
        let size = std::mem::size_of::<ModelInstance>();
        if self.seen_plan != Some(models.plan_version) {
            // The runs were re-made: every instance.
            self.seen_plan = Some(models.plan_version);
            self.runs.clone_from(&models.runs);
            self.places.clear();
            self.places.extend(models.instances.iter().map(|i| i.model));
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
        } else if !models.dirty.is_empty() {
            // Only the instances rewritten, in coalesced ranges.
            let mut dirty = std::mem::take(&mut models.dirty);
            dirty.sort_unstable();
            dirty.dedup();
            let mut i = 0;
            while i < dirty.len() {
                let mut j = i + 1;
                while j < dirty.len() && dirty[j] == dirty[j - 1] + 1 {
                    j += 1;
                }
                let (a, b) = (dirty[i] as usize, dirty[j - 1] as usize + 1);
                let data: &[u8] = bytemuck::cast_slice(&models.instances[a..b]);
                s.queue.write_buffer(&self.inst_buf, (a * size) as u64, data);
                for k in a..b {
                    self.places[k] = models.instances[k].model;
                }
                s.uploaded += data.len();
                i = j;
            }
            dirty.clear();
            models.dirty = dirty;
            self.key += 1;
        }
    }

    fn key(&self) -> u64 {
        self.key
    }

    /// Every model's wireframe; the spawn signs are the overlay's (they are
    /// not in the runs while the camera is inside one).
    fn draw_2d(&self, pass: &mut wgpu::RenderPass<'_>) {
        let mut bound = false;
        for run in self.runs.iter().filter(|r| r.class != EDITOR) {
            let Some(Some((points, edges, n))) = self.wires.get(run.model as usize) else { continue };
            if !std::mem::replace(&mut bound, true) {
                pass.set_pipeline(&self.wire_pipe);
                pass.set_vertex_buffer(1, self.inst_buf.slice(..));
            }
            pass.set_vertex_buffer(0, points.slice(..));
            pass.set_index_buffer(edges.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*n, 0, run.instances.clone());
        }
    }

    fn key_2d(&self) -> u64 {
        self.key
    }

    /// The opaque groups of every row that does not fade, as Python's sun
    /// map draws the models that cast (`_kept_shadow_models`).
    fn draw_sun_casters(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_vertex_buffer(1, self.inst_buf.slice(..));
        for run in self.runs.iter().filter(|r| r.class != FADING && !r.opaque.is_empty()) {
            let Some(Some(buf)) = self.meshes.get(run.model as usize) else { continue };
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(run.opaque.clone(), run.instances.clone());
        }
    }

    fn sun_casters_key(&self) -> u64 {
        self.key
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
        let opaque = fading || !view.hd;
        self.draw_runs(pass, view, fading, opaque, true);
    }

    fn draw_surfaces(&self, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        if self.runs.is_empty() {
            return;
        }
        self.draw_runs(pass, view, false, true, false);
    }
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
    pad0: u32,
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
    // The group's texture's slot (`tex_map` is read in the vertex stage).
    @location(5) @interpolate(flat) tex: u32,
    @location(6) @interpolate(flat) pick: vec4<f32>,
};
@vertex fn model_vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) uv: vec2<f32>,
                    @location(3) group: u32,
                    @location(4) m0: vec4<f32>, @location(5) m1: vec4<f32>, @location(6) m2: vec4<f32>,
                    @location(7) m3: vec4<f32>, @location(8) n0: vec4<f32>, @location(9) n1: vec4<f32>,
                    @location(10) n2: vec4<f32>, @location(11) mat: vec2<u32>,
                    @location(12) pick: vec4<f32>) -> MO {
    var o: MO;
    let wp = (mat4x4<f32>(m0, m1, m2, m3) * vec4<f32>(p, 1.0)).xyz;
    o.pos = u.vp * vec4<f32>(wp, 1.0);
    o.wp = wp;
    o.n = normalize(mat3x3<f32>(n0.xyz, n1.xyz, n2.xyz) * n);
    // OBJ's v is up and Python flips its images for GL; the texture
    // arrays hold them top row first.
    o.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    o.mat = mat.x + (group & mat.y);
    o.alpha = n0.w;
    o.tex = tex_map[model_mats[o.mat].tex];
    o.pick = pick;
    return o;
}
// The lamps and light volumes of `fs` (lit.frag / textured.frag's loop)
// on a surface of colour 1: the caller multiplies by its base.
fn model_lamps(cell: vec4<u32>, wp: vec3<f32>, norm: vec3<f32>, cookie_px: f32) -> vec3<f32> {
    var r = vec3<f32>(0.0);
    for (var word = 0u; word < 4u; word++) {
      var bits = cell[word];
      while (bits != 0u) {
        let k = i32(word * 32u + firstTrailingBit(bits));
        bits = bits & (bits - 1u);
        let a = lights.l[6 * k];
        let b = lights.l[6 * k + 1];
        let shape = lights.l[6 * k + 3];
        let fit = lights.l[6 * k + 4];
        var to = a.xyz - wp;
        var colour = b.rgb * cookie_tint(k, wp, cookie_px);
        if (shape.w > 0.0) {
            let off = abs(wp - lights.l[6 * k + 2].xyz);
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
            r += diff * colour * a.w * att;
        }
      }
    }
    return r;
}
// The group's surface colour and opacity (texel x tint, or its colour),
// or a negative opacity where the texel is cut out (alpha under 0.1).
fn model_base(i: MO, m: ModelMat, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let t = texel(i.uv, i.tex, dx, dy);
    if (m.textured == 1u) {
        if (t.a < 0.1) { return vec4<f32>(0.0, 0.0, 0.0, -1.0); }
        return vec4<f32>(t.rgb * m.colour.rgb, t.a * m.colour.a * i.alpha);
    }
    return vec4<f32>(m.colour.rgb, m.colour.a * i.alpha);
}
fn model_classic(i: MO) -> vec4<f32> {
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    let cell = CELLS_OF(cell_bits(i.wp));
    let cookie_px = max(length(dpdx(i.wp)), length(dpdy(i.wp)));
    let m = model_mats[i.mat];
    let s = model_base(i, m, dx, dy);
    if (s.a < 0.0 || beyond(i.wp)) { discard; }
    let base = mix(s.rgb, vec3<f32>(1.0, 0.55, 0.1), i.pick.a);
    var r = (vec3<f32>(0.1) + u.ambient.xyz) * base;
    r += model_lamps(cell, i.wp, normalize(i.n), cookie_px) * base;
    r += m.emissive.rgb;
    return vec4<f32>(mix(r, u.fog_col.rgb, fog_amount(i.wp)), s.a);
}
@fragment fn model_fs(i: MO) -> @location(0) vec4<f32> { return model_classic(i); }
@fragment fn model_fs_blend(i: MO) -> @location(0) vec4<f32> { return model_classic(i); }
// Advanced: `_TEXTURED_MAIN` / `_LIT_MAIN`, then `fioShade` as `fs_hd`
// (no sky: the map's lamps and ambient, the environment's one colour for
// reflections, distance fog).
fn model_hd(i: MO, blended: bool) -> vec4<f32> {
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    let cell = CELLS_OF(cell_bits(i.wp));
    let cookie_px = max(length(dpdx(i.wp)), length(dpdy(i.wp)));
    let to_eye = u.cam.xyz - i.wp;
    var ng = normalize(i.n);
    // A thin, two-sided surface seen from behind.
    if (dot(ng, to_eye) < 0.0) { ng = -ng; }
    // fioShade's spread of the normal across the pixel (taken here, while
    // every lane runs).
    let nx = dpdx(ng);
    let ny = dpdy(ng);
    let m = model_mats[i.mat];
    let s = model_base(i, m, dx, dy);
    if (s.a < 0.0 || beyond(i.wp)) { discard; }
    let picked = mix(s.rgb, vec3<f32>(1.0, 0.55, 0.1), i.pick.a);
    var albedo: vec3<f32>;
    var emission = to_lin(m.hd_emissive.rgb) * EMISSIVE_GAIN;
    if (m.textured == 1u) {
        albedo = to_lin(picked);
    } else {
        // An overbright colour is a light source.
        let over = max(picked.r, max(picked.g, picked.b));
        albedo = to_lin(picked / max(over, 1.0));
        if (over > 1.0) { emission += albedo * (over - 1.0) * EMISSIVE_GAIN; }
    }
    var rough = u.hd.w;
    var metal = u.hd_fog.w;
    if (m.hd_emissive.w > 0.5) {
        rough = m.surface.x;
        metal = m.surface.y;
    }
    // Material maps (normal, occlusion / roughness / metalness, emission)
    // for a textured group belong here, as for the world's surfaces: they
    // would turn `ng`, set `rough` / `metal`, darken the ambient and add
    // `albedo * glow` to `emission`. Not drawn yet (the material-map lane).
    let n = ng;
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
    var result = diffuse * (sky_light(n, open) + to_lin(vec3<f32>(0.1) + u.ambient.xyz));
    let sf = surf(n, v, diffuse, f0, rough);
    result += sun_light(sf, i.wp, ng, 1.0);
    for (var word = 0u; word < 4u; word++) {
      var bits = cell[word];
      while (bits != 0u) {
        let k = i32(word * 32u + firstTrailingBit(bits));
        bits = bits & (bits - 1u);
        let a = lights.l[6 * k];
        let shape = lights.l[6 * k + 3];
        let fit = lights.l[6 * k + 4];
        let lin = lights.l[6 * k + 5];
        let to = a.xyz - i.wp;
        var radiance: vec3<f32>;
        var l: vec3<f32>;
        if (shape.w > 0.0) {
            let off = abs(i.wp - lights.l[6 * k + 2].xyz);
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
            radiance = lin.rgb * fade;
        } else {
            let d2 = dot(to, to);
            if (d2 >= fit.w) { continue; }
            let dist = sqrt(d2);
            l = to / dist;
            var att = 1.0 - dist / lights.l[6 * k + 1].w;
            att = att * att;
            radiance = lin.rgb * pow(max(a.w * att, 0.0), 2.2) * to_lin(cookie_tint(k, i.wp, cookie_px));
        }
        if (dot(n, l) <= 0.0) { continue; }
        result += fio_light(sf, l, radiance);
      }
    }
    // Reflections: only an opaque surface's own pass (uSurfaceMode 1)
    // takes the environment's light; a smooth one is the reflection
    // pass's.
    let solid = !blended && s.a >= 0.999;
    let traced = u.refl_fallback.w < 0.5 && solid && rough < 0.5;
    if (u.refl_fallback.w < 0.5) {
        if (solid && !traced) {
            result += env_seen(v, n, rough, open) * env_brdf(f0, rough, nov);
        }
    } else {
        result += env_seen(v, n, rough, open) * env_brdf(f0, rough, nov);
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
        let at = |x: f32| [[2.0, 0.0, 0.0, 0.0], [0.0, 2.0, 0.0, 0.0], [0.0, 0.0, 2.0, 0.0], [x, 0.0, 0.0, 1.0]];
        let places: Vec<_> = [0.0, 100.0, 970.0, 985.0, 1200.0, 50.0].map(at).to_vec();
        let ball = [10.0, 0.0, 0.0, 5.0];
        let eye = [0.0, 0.0, 0.0, 1000.0];
        assert_eq!(near_runs(&places, ball, 0..6, eye), [0..4, 5..6]);
        assert_eq!(near_runs(&places, ball, 4..5, eye), []);
        assert_eq!(near_runs(&places, ball, 4..5, [1100.0, 0.0, 0.0, 1000.0]), [4..5]);
    }
}
