//! The console's debug drawing (`fio_app::debug_draw`): the spatial grid
//! (`sg`), monsters' hit spheres (`hitboxes`) and how far noises carry
//! (`debugsounds`), as `engine/view_debug_draw.py` draws them: blended
//! fills, then lines the scene hides, then lines over everything. Nothing
//! is uploaded or drawn while all three are off.

use super::{Both, Build, ScenePass, Stage, Sync, View};
use fio_app::drawn::Draw as _;

const LINE_WIDTH: f32 = 1.5;

struct Pipes {
    fill: crate::later::RenderPipeline,
    line: crate::later::RenderPipeline,
    over: crate::later::RenderPipeline,
}

pub struct DebugDraw {
    pipes: Both<Pipes>,
    own: wgpu::BindGroupLayout,
    /// The fills' vertices; the lines, the hidden ones first.
    fills: wgpu::Buffer,
    lines: wgpu::Buffer,
    counts: [u32; 3],
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    /// `scene.debug.version` uploaded.
    seen: u64,
}

fn vertex_buffer(d: &wgpu::Device, size: u64) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("debug draw"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// `data` in `buf` from its start (a larger one when it does not fit).
fn fill(s: &mut Sync<'_>, buf: &mut wgpu::Buffer, data: &[u8]) {
    if data.len() as u64 > buf.size() {
        *buf = vertex_buffer(s.device, (data.len() as u64).next_power_of_two());
    }
    if !data.is_empty() {
        s.queue.write_buffer(buf, 0, data);
    }
    s.uploaded += data.len();
}

impl Pipes {
    fn new(b: &Build<'_>, own: &wgpu::BindGroupLayout) -> Pipes {
        let module = b.module("debug draw", SHADER);
        let layout = b.layout("debug draw", &[own]);
        let line_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];
        let fill_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
        let pipe = |lines: bool, hidden: bool| {
            let mut depth = b.depth(false);
            if !hidden {
                depth.depth_compare = Some(wgpu::CompareFunction::Always);
            }
            b.device
                .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                    label: Some("debug draw"),
                    layout: Some(&layout),
                    vertex: crate::later::VertexState {
                        module: &module,
                        entry_point: Some(if lines {
                            "debug_line_vs"
                        } else {
                            "debug_fill_vs"
                        }),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: if lines { 40 } else { 28 },
                            step_mode: if lines {
                                wgpu::VertexStepMode::Instance
                            } else {
                                wgpu::VertexStepMode::Vertex
                            },
                            attributes: if lines { &line_attrs } else { &fill_attrs },
                        })],
                    },
                    fragment: Some(crate::later::FragmentState {
                        module: &module,
                        entry_point: Some(&b.fs("debug_fs")),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: b.format,
                            blend: Some(super::mark_blend(b)),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: Default::default(),
                    depth_stencil: Some(depth),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                })
        };
        Pipes {
            fill: pipe(false, true),
            line: pipe(true, true),
            over: pipe(true, false),
        }
    }
}

impl DebugDraw {
    pub fn new(b: &Build<'_>) -> DebugDraw {
        let own = b
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("debug draw"),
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
        let ubuf = b.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("debug draw"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = b.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("debug draw"),
            layout: &own,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            }],
        });
        DebugDraw {
            pipes: Both::new(Pipes::new(b, &own)),
            own,
            fills: vertex_buffer(b.device, 28),
            lines: vertex_buffer(b.device, 40),
            counts: [0; 3],
            ubuf,
            bind,
            seen: 0,
        }
    }
}

impl ScenePass for DebugDraw {
    fn name(&self) -> &'static str {
        "debug draw"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.pipes.set_advanced(b.map(|b| Pipes::new(b, &self.own)));
    }

    fn in_probes(&self) -> bool {
        false
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        if self.seen == s.scene.debug.version {
            return;
        }
        self.seen = s.scene.debug.version;
        let d = &s.scene.debug;
        self.counts = [d.fills.len(), d.lines.len(), d.over.len()].map(|n| n as u32);
        let fills = bytemuck::cast_slice::<_, u8>(&d.fills).to_vec();
        let lines = bytemuck::cast_slice::<_, u8>(&[&d.lines[..], &d.over[..]].concat()).to_vec();
        fill(s, &mut self.fills, &fills);
        fill(s, &mut self.lines, &lines);
    }

    fn key(&self) -> u64 {
        self.seen
    }

    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        if self.counts != [0; 3] {
            let u = [view.size[0] as f32, view.size[1] as f32, LINE_WIDTH, 0.0];
            view.queue
                .write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u));
        }
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Overlay]
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let [fills, lines, over] = self.counts;
        if self.counts == [0; 3] {
            return;
        }
        let p = self.pipes.of(view.hd);
        pass.set_bind_group(3, &self.bind, &[]);
        if fills > 0 {
            pass.set_pipeline(&p.fill);
            pass.set_vertex_buffer(0, self.fills.slice(..));
            pass.draw_list(0..fills, 0..1);
        }
        pass.set_vertex_buffer(0, self.lines.slice(..));
        for (pipe, rows) in [(&p.line, 0..lines), (&p.over, lines..lines + over)] {
            if !rows.is_empty() {
                pass.set_pipeline(pipe);
                pass.draw_list(0..6, rows);
            }
        }
    }
}

const SHADER: &str = r#"
struct Line { size_px: vec2<f32>, line_px: f32, pad: f32 };
@group(3) @binding(0) var<uniform> line: Line;
struct DO { @builtin(position) pos: vec4<f32>, @location(0) c: vec4<f32> };
@vertex fn debug_fill_vs(@location(0) p: vec3<f32>, @location(1) c: vec4<f32>) -> DO {
    var o: DO;
    o.pos = clip_of(p);
    o.c = c;
    return o;
}
// A segment as a quad `line_px` wide, as the collision overlay's
// (passes/collision.rs): an end behind the eye is pulled onto the near side.
@vertex fn debug_line_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec3<f32>, @location(1) b: vec3<f32>,
                         @location(2) c: vec4<f32>) -> DO {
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
    let ends = array<u32, 6>(0u, 1u, 1u, 0u, 1u, 0u);
    let sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    var p = pa;
    if (ends[vi] == 1u) { p = pb; }
    var o: DO;
    o.pos = vec4<f32>(p.xy + n * sides[vi] * p.w, p.z, p.w);
    if (pa.w < near && pb.w < near) { o.pos = vec4<f32>(0.0, 0.0, 0.0, 0.0); }
    o.c = c;
    return o;
}
@fragment fn debug_fs(i: DO) -> @location(0) vec4<f32> {
    return i.c;
}
// Advanced: the colour as scene light (the HDR target holds linear light).
@fragment fn debug_fs_hd(i: DO) -> @location(0) vec4<f32> {
    return vec4<f32>(display_to_scene(i.c.rgb), i.c.a);
}
"#;
