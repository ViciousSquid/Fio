//! The collision overlay (`renderer/core/overlays.py::
//! draw_collision_visualization`): the selected models' collision while the
//! Properties' Show is on, and the console's `showcollision` overlay, as
//! lines in their colours -- green outlines for Simplified pieces, yellow
//! boxes, cyan triangles -- two pixels wide (Python's `_set_line_width(2.0)`),
//! depth-tested over the scene. The lines are built by
//! `fio_app::model_collision` only when a Prop or the overlay changed; an
//! idle frame uploads nothing.

use fio_app::drawn::Draw as _;
use super::{Build, ScenePass, Stage, Sync, View};

/// Python's `_set_line_width(2.0)`, in pixels.
const LINE_WIDTH: f32 = 2.0;

pub struct Collision {
    classic: crate::later::RenderPipeline,
    hd: crate::later::RenderPipeline,
    buf: wgpu::Buffer,
    count: u32,
    /// The view's size and the line width (group 3), written before a view
    /// is drawn.
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    queue: crate::uploads::Queue,
    /// `scene.collision.version` uploaded.
    seen: Option<u64>,
}

impl Collision {
    pub fn new(b: &Build<'_>) -> Collision {
        let module = b.module("collision", SHADER);
        let own = b
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("collision"),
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
        let layout = b.layout("collision", &[&own]);
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        let pipe = |entry: &str, format: wgpu::TextureFormat| {
            b.device
                .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                    label: Some("collision"),
                    layout: Some(&layout),
                    vertex: crate::later::VertexState {
                        module: &module,
                        entry_point: Some("collision_vs"),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: 36,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &attrs,
                        })],
                    },
                    fragment: Some(crate::later::FragmentState {
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: Some(b.depth(false)),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                })
        };
        let ubuf = b.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("collision"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = b.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("collision"),
            layout: &own,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            }],
        });
        Collision {
            classic: pipe("collision_fs", b.scene_format),
            hd: pipe("collision_fs_hd", b.hdr_format),
            buf: b.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("collision"),
                size: 36,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            count: 0,
            ubuf,
            bind,
            queue: b.queue.clone(),
            seen: None,
        }
    }
}

impl ScenePass for Collision {
    fn name(&self) -> &'static str {
        "collision"
    }

    fn in_probes(&self) -> bool {
        false
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let overlay = &s.scene.collision;
        if self.seen == Some(overlay.version) {
            return;
        }
        self.seen = Some(overlay.version);
        let segs = overlay.segments_3d();
        let data: &[u8] = bytemuck::cast_slice(&segs);
        if data.len() as u64 > self.buf.size() {
            self.buf = s.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("collision"),
                size: (data.len() as u64).next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !data.is_empty() {
            s.queue.write_buffer(&self.buf, 0, data);
        }
        self.count = segs.len() as u32;
        s.uploaded += data.len();
    }

    fn key(&self) -> u64 {
        self.seen.unwrap_or(u64::MAX)
    }

    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        if self.count > 0 {
            let u = [view.size[0] as f32, view.size[1] as f32, LINE_WIDTH, 0.0];
            self.queue
                .write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u));
        }
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Overlay]
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(if view.hd { &self.hd } else { &self.classic });
        pass.set_bind_group(3, &self.bind, &[]);
        pass.set_vertex_buffer(0, self.buf.slice(..));
        pass.draw_list(0..6, 0..self.count);
    }
}

const SHADER: &str = r#"
// A segment as a quad `line_px` pixels wide about its projected line; an
// end behind the eye is pulled onto the near side first.
struct Line { size_px: vec2<f32>, line_px: f32, pad: f32 };
@group(3) @binding(0) var<uniform> line: Line;
struct CO { @builtin(position) pos: vec4<f32>, @location(0) c: vec3<f32> };
@vertex fn collision_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec3<f32>, @location(1) b: vec3<f32>,
                        @location(2) c: vec3<f32>) -> CO {
    var pa = clip_of(a);
    var pb = clip_of(b);
    let near = 1e-4;
    if (pa.w < near && pb.w >= near) { pa = mix(pa, pb, (near - pa.w) / (pb.w - pa.w)); }
    if (pb.w < near && pa.w >= near) { pb = mix(pb, pa, (near - pb.w) / (pa.w - pb.w)); }
    let sa = pa.xy / pa.w * line.size_px * 0.5;
    let sb = pb.xy / pb.w * line.size_px * 0.5;
    var d = sb - sa;
    if (dot(d, d) < 1e-12) { d = vec2<f32>(1.0, 0.0); }
    let n = normalize(vec2<f32>(-d.y, d.x)) * line.line_px * 0.5 / (line.size_px * 0.5);
    // Two triangles: (a-, b-, b+), (a-, b+, a+).
    let ends = array<u32, 6>(0u, 1u, 1u, 0u, 1u, 0u);
    let sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    var p = pa;
    if (ends[vi] == 1u) { p = pb; }
    var o: CO;
    o.pos = vec4<f32>(p.xy + n * sides[vi] * p.w, p.z, p.w);
    if (pa.w < near && pb.w < near) { o.pos = vec4<f32>(0.0, 0.0, 0.0, 0.0); }
    o.c = c;
    return o;
}
@fragment fn collision_fs(i: CO) -> @location(0) vec4<f32> {
    return vec4<f32>(i.c, 1.0);
}
// Advanced: the colour as scene light (the HDR target holds linear light).
@fragment fn collision_fs_hd(i: CO) -> @location(0) vec4<f32> {
    return vec4<f32>(display_to_scene(i.c), -1.0);
}
"#;
