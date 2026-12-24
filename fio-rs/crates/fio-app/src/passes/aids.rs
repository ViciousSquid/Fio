//! The editor's aids in the 3D view (`fio_app::view_aids`): the floor grid,
//! the faces held up, lines the scene hides (portals, links), then lines over everything (the
//! selected brushes' outlines, light volumes). Uploaded when they change;
//! nothing while there are none.

use fio_app::drawn::Draw as _;
use super::{Build, ScenePass, Stage, Sync, View};
use fio_app::view_marks::Line3;

/// One pipeline per target format: Classic's, Advanced's.
type Pair = [crate::later::RenderPipeline; 2];

pub struct Aids {
    line: Pair,
    over: Pair,
    grid: Pair,
    face: Pair,
    lines: wgpu::Buffer,
    counts: [u32; 2],
    /// The faces' corners, and how many.
    faces: wgpu::Buffer,
    corners: u32,
    grid_at: [f32; 2],
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    seen: (u64, u64),
}

fn vertices(d: &wgpu::Device, size: u64) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aids"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Aids {
    pub fn new(b: &Build<'_>) -> Aids {
        let module = b.module("aids", SHADER);
        let own = b
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("aids"),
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
        let layout = b.layout("aids", &[&own]);
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4];
        let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
        let line_rows = [Some(wgpu::VertexBufferLayout {
            array_stride: 64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &attrs,
        })];
        let corner_rows = [Some(wgpu::VertexBufferLayout {
            array_stride: 28,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &corner,
        })];
        let pipe = |vs: &str,
                    fs: [&str; 2],
                    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                    compare: wgpu::CompareFunction|
         -> Pair {
            [(b.scene_format, fs[0]), (b.hdr_format, fs[1])].map(|(format, entry)| {
                let mut depth = b.depth(false);
                depth.depth_compare = Some(compare);
                b.device
                    .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                        label: Some("aids"),
                        layout: Some(&layout),
                        vertex: crate::later::VertexState {
                            module: &module,
                            entry_point: Some(vs),
                            compilation_options: Default::default(),
                            buffers,
                        },
                        fragment: Some(crate::later::FragmentState {
                            module: &module,
                            entry_point: Some(entry),
                            compilation_options: Default::default(),
                            targets: &[Some(wgpu::ColorTargetState {
                                format,
                                blend: Some(super::mark_blend(b, format)),
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                        }),
                        primitive: Default::default(),
                        depth_stencil: Some(depth),
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    })
            })
        };
        let ubuf = b.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aids"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = b.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aids"),
            layout: &own,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            }],
        });
        let fs = ["aid_fs", "aid_fs_hd"];
        Aids {
            line: pipe("aid_vs", fs, &line_rows, wgpu::CompareFunction::LessEqual),
            over: pipe("aid_vs", fs, &line_rows, wgpu::CompareFunction::Always),
            grid: pipe(
                "aid_grid_vs",
                ["aid_grid_fs", "aid_grid_fs_hd"],
                &[],
                wgpu::CompareFunction::LessEqual,
            ),
            face: pipe(
                "aid_face_vs",
                fs,
                &corner_rows,
                wgpu::CompareFunction::LessEqual,
            ),
            faces: vertices(b.device, 28),
            corners: 0,
            lines: vertices(b.device, 64),
            counts: [0; 2],
            grid_at: [0.0; 2],
            ubuf,
            bind,
            seen: (0, 0),
        }
    }
}

impl ScenePass for Aids {
    fn name(&self) -> &'static str {
        "aids"
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let a = &s.scene.aids;
        if self.seen == (a.version, a.lines_version) {
            return;
        }
        self.grid_at = a.grid;
        if self.seen.1 != a.lines_version {
            self.counts = [a.hidden.len() as u32, a.over.len() as u32];
            let all: Vec<Line3> = [&a.hidden[..], &a.over[..]].concat();
            let data: &[u8] = bytemuck::cast_slice(&all);
            if data.len() as u64 > self.lines.size() {
                self.lines = vertices(s.device, (data.len() as u64).next_power_of_two());
            }
            if !data.is_empty() {
                s.queue.write_buffer(&self.lines, 0, data);
            }
            s.uploaded += data.len();
            let corners: Vec<[f32; 7]> = a
                .faces
                .iter()
                .flat_map(|f| {
                    f.corners
                        .iter()
                        .map(|&[x, y, z]| [x, y, z, f.fill[0], f.fill[1], f.fill[2], f.fill[3]])
                })
                .collect();
            self.corners = corners.len() as u32;
            let data: &[u8] = bytemuck::cast_slice(&corners);
            if data.len() as u64 > self.faces.size() {
                self.faces = vertices(s.device, (data.len() as u64).next_power_of_two());
            }
            if !data.is_empty() {
                s.queue.write_buffer(&self.faces, 0, data);
            }
            s.uploaded += data.len();
        }
        self.seen = (a.version, a.lines_version);
    }

    fn key(&self) -> u64 {
        self.seen.0
    }

    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        let u = [
            view.size[0] as f32,
            view.size[1] as f32,
            self.grid_at[0],
            self.grid_at[1],
        ];
        view.queue
            .write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u));
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Overlay]
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let [hidden, over] = self.counts;
        if view.seen_from.is_some() || (self.grid_at[0] == 0.0 && hidden + over + self.corners == 0)
        {
            return;
        }
        let hd = usize::from(view.hd);
        pass.set_bind_group(3, &self.bind, &[]);
        if self.grid_at[0] > 0.0 {
            pass.set_pipeline(&self.grid[hd]);
            pass.draw_list(0..6, 0..1);
        }
        if self.corners > 0 {
            pass.set_pipeline(&self.face[hd]);
            pass.set_vertex_buffer(0, self.faces.slice(..));
            pass.draw_list(0..self.corners, 0..1);
        }
        pass.set_vertex_buffer(0, self.lines.slice(..));
        for (pipe, rows) in [(&self.line, 0..hidden), (&self.over, hidden..hidden + over)] {
            if !rows.is_empty() {
                pass.set_pipeline(&pipe[hd]);
                pass.draw_list(0..9, rows);
            }
        }
    }
}

const SHADER: &str = r#"
struct Aid { size_px: vec2<f32>, grid: f32, world: f32 };
@group(3) @binding(0) var<uniform> aid: Aid;
struct AO {
    @builtin(position) pos: vec4<f32>,
    @location(0) c: vec4<f32>,
    // Along the line: pixels, and world units.
    @location(1) @interpolate(linear) along_px: f32,
    @location(2) along: f32,
    @location(3) @interpolate(flat) dash: vec2<f32>,
    // A disc's pixel from its middle, and its radius (0: a line).
    @location(4) @interpolate(linear) at: vec2<f32>,
    @location(5) @interpolate(flat) r: f32,
};
// `p` as it is seen, `by` units nearer the eye.
fn lifted(p: vec3<f32>, by: f32) -> vec3<f32> {
    let d = u.cam.xyz - p;
    return p + d * min(by / max(length(d), 1e-3), 0.5);
}
@vertex fn aid_face_vs(@location(0) p: vec3<f32>, @location(1) c: vec4<f32>) -> AO {
    var o: AO;
    o.c = c;
    o.pos = clip_of(lifted(p, 0.5));
    return o;
}
// A line as a quad `a.w` pixels wide (vertices 0 to 5) with an arrowhead
// `b.w` pixels long at its end (6 to 8); or a disc.
@vertex fn aid_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec4<f32>, @location(1) b: vec4<f32>,
                  @location(2) c: vec4<f32>, @location(3) d4: vec4<f32>) -> AO {
    var o: AO;
    o.c = c;
    o.dash = d4.xy;
    var pa = clip_of(lifted(a.xyz, d4.w));
    var pb = clip_of(lifted(b.xyz, d4.w));
    let half_px = aid.size_px * 0.5;
    let near = 1e-4;
    let ends = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    let sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    if (d4.z > 0.5) {
        if (pa.w < near || vi > 5u) { return o; }
        o.r = a.w;
        o.at = vec2<f32>(ends[vi] * 2.0 - 1.0, sides[vi]) * (a.w + 1.0);
        o.pos = vec4<f32>(pa.xy + o.at / half_px * pa.w, pa.zw);
        return o;
    }
    if (pa.w < near && pb.w < near) { return o; }
    let whole = distance(a.xyz, b.xyz);
    var from_ = 0.0;
    var to = 1.0;
    if (pa.w < near) { from_ = (near - pa.w) / (pb.w - pa.w); }
    if (pb.w < near) { to = (near - pa.w) / (pb.w - pa.w); }
    let qa = mix(pa, pb, from_);
    let qb = mix(pa, pb, to);
    let sa = qa.xy / qa.w * half_px;
    let sb = qb.xy / qb.w * half_px;
    var d = sb - sa;
    let l = length(d);
    if (l < 1e-6) { d = vec2<f32>(1.0, 0.0); } else { d = d / l; }
    let n = vec2<f32>(-d.y, d.x);
    if (vi > 5u) {
        if (b.w <= 0.0 || pb.w < near || l < b.w) { return o; }
        let t = array<vec2<f32>, 3>(vec2<f32>(0.0, 0.0), vec2<f32>(-0.866, 0.5), vec2<f32>(-0.866, -0.5));
        let q = t[vi - 6u] * b.w;
        o.dash = vec2<f32>(0.0);
        o.pos = vec4<f32>(qb.xy + (d * q.x + n * q.y) / half_px * qb.w, qb.zw);
        return o;
    }
    let e = ends[vi];
    var p = mix(qa, qb, e);
    // A line on a surface is on it, not in and out of it (as the grid).
    p.z -= 3e-7 * p.w;
    o.along_px = l * e;
    o.along = whole * mix(from_, to, e);
    o.pos = vec4<f32>(p.xy + n * max(a.w, 1.0) * 0.5 * sides[vi] / half_px * p.w, p.zw);
    return o;
}
fn aid_colour(i: AO) -> vec4<f32> {
    if (i.r > 0.0) { return vec4<f32>(i.c.rgb, i.c.a * clamp(i.r + 0.5 - length(i.at), 0.0, 1.0)); }
    let on = abs(i.dash.x);
    if (on > 0.0) {
        let x = select(i.along, i.along_px, i.dash.x < 0.0);
        let period = on + abs(i.dash.y);
        if (x - floor(x / period) * period > on) { discard; }
    }
    return i.c;
}
@fragment fn aid_fs(i: AO) -> @location(0) vec4<f32> { return aid_colour(i); }
// Advanced: the colour as scene light (the HDR target holds linear light).
@fragment fn aid_fs_hd(i: AO) -> @location(0) vec4<f32> {
    let c = aid_colour(i);
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}

struct GO { @builtin(position) pos: vec4<f32>, @location(0) p: vec2<f32> };
@vertex fn aid_grid_vs(@builtin(vertex_index) vi: u32) -> GO {
    let c = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    var o: GO;
    o.p = c[vi] * aid.world;
    o.pos = clip_of(vec3<f32>(o.p.x, 0.0, o.p.y));
    // A hair nearer: on a floor laid at its height, not in and out of it.
    o.pos.z -= 3e-7 * o.pos.w;
    return o;
}
// Lines a pixel wide. Where they crowd together far off, every other one
// fades, then every other of those: never a grey sheet or a moire.
fn aid_grid(p: vec2<f32>) -> f32 {
    let w = max(fwidth(p), vec2<f32>(1e-6));
    let gap = max(w.x, w.y) * 8.0 / aid.grid;
    let level = max(log2(gap), 0.0);
    var g = aid.grid * exp2(floor(level));
    var a = 0.0;
    for (var k = 0; k < 2; k++) {
        let d = abs(p / g - round(p / g)) * g / w;
        let line = clamp(1.0 - min(d.x, d.y), 0.0, 1.0);
        a = max(a, line * select(1.0, 1.0 - fract(level), k == 0));
        g = g * 2.0;
    }
    // Edge on, the floor is one line.
    return a * clamp(1.5 - gap / 64.0, 0.0, 1.0);
}
@fragment fn aid_grid_fs(i: GO) -> @location(0) vec4<f32> {
    return vec4<f32>(0.2, 0.2, 0.2, aid_grid(i.p));
}
@fragment fn aid_grid_fs_hd(i: GO) -> @location(0) vec4<f32> {
    return vec4<f32>(display_to_scene(vec3<f32>(0.2)), aid_grid(i.p));
}
"#;
