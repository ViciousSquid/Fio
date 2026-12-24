//! The brushes drawn as volumes and as lines (`fio_app::brush_shapes`).
//!
//! [`Tools`]: the trigger and gravity volumes, see-through, while editing
//! (`draw_lit_brushes_optimized(is_transparent_pass=True)`: lit in their
//! own colours at `[Display] ToolOpacity`, before the water) and the clip
//! brushes over the finished scene (`draw_clip_faces`: the clip texture on
//! their near faces; on every face once the eye is inside one).
//!
//! [`Wire`]: every brush's true edges for the Wireframe display
//! (`draw_brush_edges` + `draw_distance_pass`), coloured by their distance
//! here as they are drawn, so nothing is read back.
//!
//! Buffers are written only when a brush they hold, the selection or the
//! view's filters changed.

use crate::multisample::Sampled;
use fio_app::brush_shapes::{clip_uv, Display, Kind, GRAVITY_COLOUR, TRIGGER_COLOUR};
use fio_app::drawn::{self, Draw as _};
use fio_world::ObjectRef;

use super::{Build, ScenePass, Stage, Sync, View};

/// Position, normal, colour (a: 1 lit, 0 as it is), texture coordinates.
const FLOATS: usize = 12;
type Vert = [f32; FLOATS];

/// `_SELECTED_COLOR`.
const SELECTED: [f32; 3] = [1.0, 1.0, 0.0];

/// `make`s one of its description.
fn pipeline<T>(
    b: &Build<'_>,
    make: impl FnOnce(&crate::later::RenderPipelineDescriptor<'_>) -> T,
    module: &crate::later::ShaderModule,
    layout: &wgpu::PipelineLayout,
    [vs, fs]: [&str; 2],
    format: wgpu::TextureFormat,
    topology: wgpu::PrimitiveTopology,
    cull: Option<wgpu::Face>,
    opaque: bool,
) -> T {
    make(&crate::later::RenderPipelineDescriptor {
        label: Some("shapes"),
        layout: Some(layout),
        vertex: crate::later::VertexState {
            module,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: (FLOATS * 4) as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2],
            })],
        },
        fragment: Some(crate::later::FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: (!opaque).then_some(super::mark_blend(b, format)),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology,
            cull_mode: cull,
            ..Default::default()
        },
        depth_stencil: Some(b.depth(opaque)),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// A vertex buffer written whole, grown as needed.
#[derive(Default)]
struct Verts {
    buf: Option<wgpu::Buffer>,
    count: u32,
}

impl Verts {
    fn write(&mut self, s: &mut Sync<'_>, data: &[Vert]) {
        self.count = data.len() as u32;
        if data.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(data);
        if self
            .buf
            .as_ref()
            .is_none_or(|b| b.size() < bytes.len() as u64)
        {
            self.buf = Some(s.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("shapes"),
                size: (bytes.len() as u64).next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        s.queue
            .write_buffer(self.buf.as_ref().expect("made above"), 0, bytes);
        s.uploaded += bytes.len();
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, pipe: &wgpu::RenderPipeline) {
        if let (Some(b), true) = (&self.buf, self.count > 0) {
            pass.set_pipeline(pipe);
            pass.set_vertex_buffer(0, b.slice(..));
            pass.draw_list(0..self.count, 0..1);
        }
    }

    /// The same of lines.
    fn draw_lines(&self, pass: &mut wgpu::RenderPass<'_>, pipe: &wgpu::RenderPipeline) {
        if let (Some(b), true) = (&self.buf, self.count > 0) {
            pass.set_pipeline(pipe);
            pass.set_vertex_buffer(0, b.slice(..));
            pass.draw_lines(0..self.count, 0..1);
        }
    }
}

/// What a pass here was last made from: the shapes, the filters, the
/// selection (the scene's generation).
type Seen = (u64, u64, u64);

pub struct Tools {
    /// `[classic, hd]`.
    volumes: [crate::later::RenderPipeline; 2],
    lines: [crate::later::RenderPipeline; 2],
    /// `[classic, hd]` x `[near faces, every face]`.
    clip: [[crate::later::RenderPipeline; 2]; 2],
    faces: Verts,
    edges: Verts,
    clips: Verts,
    /// The clip brushes' boxes: whether the eye is in one.
    boxes: Vec<([f32; 3], [f32; 3])>,
    /// How many trigger and gravity brushes there are.
    others: usize,
    /// The clip texture's id and the opacity (group 3).
    own: wgpu::Buffer,
    bind: wgpu::BindGroup,
    own_seen: Option<[u32; 4]>,
    seen: Option<(Seen, bool)>,
    shown: bool,
    version: u64,
}

impl Tools {
    pub fn new(b: &Build<'_>) -> Tools {
        let module = b.module("tool brushes", &format!("{SHADER}{TOOLS}"));
        let own_layout = b
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("tool brushes"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let layout = b.layout("tool brushes", &[&own_layout]);
        let pipe = |fs: &str, format, topology, cull| {
            pipeline(
                b,
                |d| b.device.create_render_pipeline(d),
                &module,
                &layout,
                [
                    if fs.starts_with("clip") {
                        "clip_vs"
                    } else {
                        "shape_vs"
                    },
                    fs,
                ],
                format,
                topology,
                cull,
                false,
            )
        };
        use wgpu::PrimitiveTopology::{LineList, TriangleList};
        let near = Some(wgpu::Face::Back);
        let own = b.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tool brushes"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = b.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tool brushes"),
            layout: &own_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: own.as_entire_binding(),
            }],
        });
        let (sf, hf) = (b.scene_format, b.hdr_format);
        Tools {
            volumes: [
                pipe("volume_fs", sf, TriangleList, None),
                pipe("volume_fs_hd", hf, TriangleList, None),
            ],
            lines: [
                pipe("volume_fs", sf, LineList, None),
                pipe("volume_fs_hd", hf, LineList, None),
            ],
            clip: [
                [
                    pipe("clip_fs", sf, TriangleList, near),
                    pipe("clip_fs", sf, TriangleList, None),
                ],
                [
                    pipe("clip_fs_hd", hf, TriangleList, near),
                    pipe("clip_fs_hd", hf, TriangleList, None),
                ],
            ],
            faces: Verts::default(),
            edges: Verts::default(),
            clips: Verts::default(),
            boxes: Vec::new(),
            others: 0,
            own,
            bind,
            own_seen: None,
            seen: None,
            shown: false,
            version: 0,
        }
    }
}

impl ScenePass for Tools {
    fn name(&self) -> &'static str {
        "tool brushes"
    }

    fn in_probes(&self) -> bool {
        false
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let (shown, filled, opacity) = (
            s.scene.tools.shown,
            s.scene.tools.filled,
            s.scene.tools.opacity,
        );
        if shown != self.shown {
            self.shown = shown;
            self.version += 1;
        }
        if !shown {
            return;
        }
        let key = (
            (
                s.scene.tools.shapes.version,
                s.scene.filtered_version,
                s.scene.generation,
            ),
            filled,
        );
        if self.seen != Some(key) {
            self.seen = Some(key);
            self.boxes.clear();
            fio_prof::tally::rows(s.scene.tools.shapes.rows.len());
            self.others = 0;
            let (mut faces, mut edges, mut clips) = (Vec::new(), Vec::new(), Vec::new());
            for r in s.scene.tools.shapes.rows.values() {
                let o = ObjectRef::Brush(r.handle);
                if s.scene.filtered.contains(&o) {
                    continue;
                }
                self.others += usize::from(r.kind != Kind::Clip);
                let picked = s.scene.is_selected(&o);
                let vert = |v: &[f32; 6], c: [f32; 3], lit: f32, uv: [f32; 2]| -> Vert {
                    [
                        v[0], v[1], v[2], v[3], v[4], v[5], c[0], c[1], c[2], lit, uv[0], uv[1],
                    ]
                };
                let colour = match r.kind {
                    Kind::Gravity => GRAVITY_COLOUR,
                    _ => TRIGGER_COLOUR,
                };
                if r.kind == Kind::Clip {
                    clips.extend(r.tris.iter().map(|v| {
                        vert(
                            v,
                            [1.0; 3],
                            0.0,
                            clip_uv([v[0], v[1], v[2]], [v[3], v[4], v[5]]),
                        )
                    }));
                    self.boxes.push((r.lo, r.hi));
                } else if filled {
                    faces.extend(r.tris.iter().map(|v| vert(v, colour, 1.0, [0.0; 2])));
                }
                // A selected one is outlined; the others are lines alone
                // when they are not filled.
                if picked || (!filled && r.kind != Kind::Clip) {
                    let c = if picked { SELECTED } else { colour };
                    edges.extend(
                        r.edges
                            .iter()
                            .map(|p| vert(&[p[0], p[1], p[2], 0.0, 1.0, 0.0], c, 0.0, [0.0; 2])),
                    );
                }
            }
            self.faces.write(s, &faces);
            self.edges.write(s, &edges);
            self.clips.write(s, &clips);
            self.version += 1;
        }
        // Looked up again only while there is something to paint with it.
        let id = match (self.clips.count > 0, s.scene.textures.as_mut()) {
            (true, Some(t)) => t.resolve(fio_geometry::tool_textures::CLIP).0,
            _ => fio_app::textures::MISSING,
        };
        let own = [id, opacity.to_bits(), 0, 0];
        if self.own_seen != Some(own) {
            self.own_seen = Some(own);
            s.queue
                .write_buffer(&self.own, 0, bytemuck::cast_slice(&own));
            self.version += 1;
        }
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Blended, Stage::Overlay]
    }

    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        if !self.shown {
            return;
        }
        let hd = usize::from(view.hd);
        pass.set_bind_group(3, &self.bind, &[]);
        if stage == Stage::Blended {
            drawn::brushes(self.others);
            self.faces.draw(pass, &self.volumes[hd]);
            self.edges.draw_lines(pass, &self.lines[hd]);
        } else {
            drawn::brushes(self.boxes.len());
            let e = view.cam.pos;
            fio_prof::tally::rows(self.boxes.len());
            let inside = self
                .boxes
                .iter()
                .any(|(lo, hi)| (0..3).all(|a| lo[a] - 1.0 <= e[a] && e[a] <= hi[a] + 1.0));
            self.clips.draw(pass, &self.clip[hd][usize::from(inside)]);
        }
    }
}

pub struct Wire {
    /// `[classic, hd]` x `[by distance, white]`.
    pipes: [[Sampled; 2]; 2],
    /// Whether the renderer draws the triangles of the Overlay display
    /// itself (`Features::POLYGON_MODE_LINE`); else the edges stand in.
    lines: bool,
    edges: Verts,
    /// How many brushes those are of.
    brushes: usize,
    seen: Option<Seen>,
    version: u64,
}

impl Wire {
    pub fn new(b: &Build<'_>) -> Wire {
        let wgsl = || format!("{SHADER}{WIRE}");
        let module = b.module("brush edges", &wgsl());
        let layout = b.layout("brush edges", &[]);
        let pipe = |fs: &str, format, opaque| {
            let make = |d: &crate::later::RenderPipelineDescriptor<'_>| {
                Sampled::new(b.device, b.again("brush edges", wgsl), d)
            };
            pipeline(
                b,
                make,
                &module,
                &layout,
                ["shape_vs", fs],
                format,
                wgpu::PrimitiveTopology::LineList,
                None,
                opaque,
            )
        };
        Wire {
            pipes: [
                [
                    pipe("wire_fs", b.scene_format, true),
                    pipe("white_fs", b.scene_format, false),
                ],
                [
                    pipe("wire_fs_hd", b.hdr_format, true),
                    pipe("white_fs_hd", b.hdr_format, false),
                ],
            ],
            lines: b
                .device
                .features()
                .contains(wgpu::Features::POLYGON_MODE_LINE),
            edges: Verts::default(),
            brushes: 0,
            seen: None,
            version: 0,
        }
    }
}

impl ScenePass for Wire {
    fn name(&self) -> &'static str {
        "brush edges"
    }

    fn in_probes(&self) -> bool {
        false
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        if !s.scene.wants_edges() {
            if self.seen.take().is_some() {
                self.edges = Verts::default();
                self.version += 1;
            }
            return;
        }
        let key = (
            s.scene.edges.version,
            s.scene.filtered_version,
            s.scene.generation,
        );
        if self.seen == Some(key) {
            return;
        }
        self.seen = Some(key);
        self.version += 1;
        let mut data: Vec<Vert> = Vec::new();
        fio_prof::tally::rows(s.scene.edges.rows.len());
        self.brushes = 0;
        for r in s.scene.edges.rows.values() {
            let o = ObjectRef::Brush(r.handle);
            if s.scene.filtered.contains(&o) {
                continue;
            }
            self.brushes += 1;
            // A selected brush in its colour, the rest by distance.
            let own = f32::from(u8::from(s.scene.is_selected(&o)));
            let [r0, g0, b0] = SELECTED;
            data.extend(
                r.edges
                    .iter()
                    .map(|p| [p[0], p[1], p[2], 0.0, 1.0, 0.0, r0, g0, b0, own, 0.0, 0.0]),
            );
        }
        self.edges.write(s, &data);
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Opaque]
    }

    fn free_samples(&mut self) {
        self.pipes.iter_mut().flatten().for_each(Sampled::free);
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let [distance, white] = &self.pipes[usize::from(view.hd)];
        match view.display {
            Display::Wireframe => {
                drawn::brushes(self.brushes);
                self.edges.draw_lines(pass, distance.at(view.samples));
            }
            // (The same brushes again.)
            Display::Overlay if !self.lines => self.edges.draw_lines(pass, white.at(view.samples)),
            _ => {}
        }
    }
}

/// The vertex stage of both.
const SHADER: &str = r#"
@vertex fn shape_vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec4<f32>,
                    @location(3) uv: vec2<f32>) -> VO {
    // The world's vertex: white (texture 0), bits 0.
    var o = vs_common(p, n, c.rgb, 0.0, uv, 0.0);
    o.unlit = select(1u, 0u, c.a > 0.5);
    return o;
}
"#;

const TOOLS: &str = r#"
struct Tool { clip: u32, opacity: f32, pad0: f32, pad1: f32 };
@group(3) @binding(0) var<uniform> tool: Tool;
fn volume(i: VO) -> vec4<f32> {
    // Lines are drawn as they are; at 30% they would hardly be seen.
    return vec4<f32>(shade_classic(i).rgb, select(tool.opacity, max(tool.opacity, 0.85), i.unlit == 1u));
}
@fragment fn volume_fs(i: VO) -> @location(0) vec4<f32> { return volume(i); }
@fragment fn volume_fs_hd(i: VO) -> @location(0) vec4<f32> {
    let c = volume(i);
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}
@vertex fn clip_vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec4<f32>,
                   @location(3) uv: vec2<f32>) -> VO {
    return vs_common(p, n, c.rgb, 0.0, uv, f32(tool.clip));
}
fn clip_colour(i: VO) -> vec4<f32> {
    let t = texel(i.uv, i.tex_id, dpdx(i.uv), dpdy(i.uv));
    if (beyond(i.wp)) { discard; }
    return vec4<f32>(t.rgb, tool.opacity);
}
@fragment fn clip_fs(i: VO) -> @location(0) vec4<f32> { return clip_colour(i); }
@fragment fn clip_fs_hd(i: VO) -> @location(0) vec4<f32> {
    let c = clip_colour(i);
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}
"#;

const WIRE: &str = r#"
fn wire(i: VO) -> vec3<f32> {
    // (`unlit`: not selected.)
    return select(i.c, wire_colour(i.wp), i.unlit == 1u);
}
@fragment fn wire_fs(i: VO) -> @location(0) vec4<f32> { return vec4<f32>(wire(i), 1.0); }
@fragment fn wire_fs_hd(i: VO) -> @location(0) vec4<f32> { return vec4<f32>(display_to_scene(wire(i)), 1.0); }
@fragment fn white_fs(i: VO) -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
@fragment fn white_fs_hd(i: VO) -> @location(0) vec4<f32> { return vec4<f32>(display_to_scene(vec3<f32>(1.0)), 1.0); }
"#;
