//! The 2D views' marks on the GPU (`fio_app::view_marks`): the entities'
//! icons, radii and arrows, their models' wireframes, the portals, the
//! light volumes and the links, drawn into each view's picture after the
//! brushes, in `View2D.paintEvent`'s order. Panning and zooming only move
//! the camera: the instances are in world space, their sizes in pixels.

use fio_app::drawn::Draw as _;
use std::collections::HashMap;
use std::sync::Arc;

use crate::gfx::{GpuPool, View2DUniform};
use fio_app::model_wire::Wire;
use fio_app::view_marks::{ViewMarks, BODY, OVER, UNDER};

/// A wireframe's instance: `Placed::at`, column by column.
type At = [[f32; 3]; 4];

/// One entity drawn as its model's wireframe.
struct Placed {
    model: u32,
    at: At,
    /// Its box's centre and half extents in the world, and its largest
    /// scale.
    centre: [f32; 3],
    half: [f32; 3],
    scale: f32,
}

pub struct Marks2D {
    pipe: crate::later::RenderPipeline,
    wire_pipe: crate::later::RenderPipeline,
    layers: [GpuPool; 3],
    links: GpuPool,
    pairs: GpuPool,
    /// Each model's edges, uploaded when first drawn.
    edges: HashMap<u32, (wgpu::Buffer, Arc<Wire>)>,
    /// The wireframes, by model.
    placed: Vec<Placed>,
    placed_seen: Option<u64>,
    /// Each view's visible instances (written when the view is drawn).
    seen_in: [wgpu::Buffer; 3],
    /// Whether the links are drawn (F12).
    pub show_links: bool,
    /// Animated links: how far along the arrows are, 0 to 1 (None: still).
    pub travel: Option<f32>,
    /// The ground each view shows, with the version it was uploaded at.
    ground: [(wgpu::Buffer, u32, u64); 3],
    travel_pipe: crate::later::RenderPipeline,
    version: u64,
}

fn vertices(d: &wgpu::Device, size: u64) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("marks"),
        size: size.max(48),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Marks2D {
    /// `groups`: the view's uniform, the texture arrays.
    pub fn new(
        d: &crate::later::Device,
        groups: [&wgpu::BindGroupLayout; 2],
        format: wgpu::TextureFormat,
    ) -> Marks2D {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("marks"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("marks"),
            bind_group_layouts: &groups.map(Some),
            immediate_size: 0,
        });
        let target = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pipe = |vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout>], topology| {
            d.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("marks"),
                layout: Some(&layout),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &target,
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let mark =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Uint32x2];
        let end = wgpu::vertex_attr_array![0 => Float32x3];
        let at = wgpu::vertex_attr_array![1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Float32x3];
        let (vertex, instance) = (wgpu::VertexStepMode::Vertex, wgpu::VertexStepMode::Instance);
        let pool = || GpuPool::new(d, wgpu::BufferUsages::VERTEX);
        Marks2D {
            pipe: pipe(
                "mark_vs",
                "mark_fs",
                &[Some(wgpu::VertexBufferLayout {
                    array_stride: 64,
                    step_mode: instance,
                    attributes: &mark,
                })],
                wgpu::PrimitiveTopology::TriangleStrip,
            ),
            wire_pipe: pipe(
                "wire_vs",
                "wire_fs",
                &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 12,
                        step_mode: vertex,
                        attributes: &end,
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 48,
                        step_mode: instance,
                        attributes: &at,
                    }),
                ],
                wgpu::PrimitiveTopology::LineList,
            ),
            layers: std::array::from_fn(|_| pool()),
            links: pool(),
            pairs: pool(),
            edges: HashMap::new(),
            placed: Vec::new(),
            placed_seen: None,
            seen_in: std::array::from_fn(|_| vertices(d, 48)),
            show_links: true,
            travel: None,
            ground: std::array::from_fn(|_| (vertices(d, 64), 0, 0)),
            travel_pipe: pipe(
                "travel_vs",
                "mark_fs",
                &[Some(wgpu::VertexBufferLayout {
                    array_stride: 64,
                    step_mode: instance,
                    attributes: &mark,
                })],
                wgpu::PrimitiveTopology::TriangleList,
            ),
            version: 0,
        }
    }

    /// Upload what changed; the bytes written.
    pub fn sync(
        &mut self,
        d: &wgpu::Device,
        q: &crate::uploads::Queue,
        m: &mut ViewMarks,
    ) -> usize {
        if self.version == m.version && self.placed_seen.is_some() {
            return 0;
        }
        self.version = m.version;
        let mut n = 0;
        for (g, from) in self.ground.iter_mut().zip(&m.ground) {
            if g.2 != from.version {
                let data: &[u8] = bytemuck::cast_slice(&from.marks);
                if data.len() as u64 > g.0.size() {
                    g.0 = vertices(d, (data.len() as u64).next_power_of_two());
                }
                if !data.is_empty() {
                    q.write_buffer(&g.0, 0, data);
                }
                n += data.len();
                (g.1, g.2) = (from.marks.len() as u32, from.version);
            }
        }
        for (g, p) in self.layers.iter_mut().zip(&mut m.layers) {
            n += g.sync(d, q, p);
        }
        n += self.links.sync(d, q, &mut m.links_pool);
        n += self.pairs.sync(d, q, &mut m.pairs_pool);
        if self.placed_seen != Some(m.wires_version) {
            let _stage = fio_prof::tally::within("2D wireframes");
            self.placed_seen = Some(m.wires_version);
            self.placed.clear();
            for p in m.wires() {
                // The same model read again (another project) is another wire.
                let held = self
                    .edges
                    .get(&p.model)
                    .is_some_and(|(_, w)| Arc::ptr_eq(w, &p.wire));
                if !held {
                    let data: &[u8] = bytemuck::cast_slice(&p.wire.ends);
                    let buf = vertices(d, data.len() as u64);
                    q.write_buffer(&buf, 0, data);
                    n += data.len();
                    self.edges.insert(p.model, (buf, p.wire.clone()));
                }
                let (centre, half) = p.reach([0.0; 3]);
                let scale = (0..3)
                    .map(|i| p.at[i].iter().map(|v| v * v).sum::<f32>().sqrt())
                    .fold(0.0, f32::max);
                self.placed.push(Placed {
                    model: p.model,
                    at: p.at,
                    centre,
                    half,
                    scale,
                });
            }
            fio_prof::tally::rows(self.placed.len());
            self.placed.sort_by_key(|p| p.model);
        }
        n
    }

    /// What a 2D view's picture depends on here.
    pub fn key(&self) -> (u64, bool) {
        (self.version, self.show_links)
    }

    fn pool(&self, pass: &mut wgpu::RenderPass<'_>, p: &GpuPool) {
        if p.len > 0 {
            pass.set_pipeline(&self.pipe);
            pass.set_vertex_buffer(0, p.buf.slice(..));
            pass.draw_strip(0..4, 0..p.len);
        }
    }

    /// A view's ground, under its brushes (group 0 is bound).
    pub fn draw_ground(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        textures: &wgpu::BindGroup,
        view: usize,
    ) {
        let g = &self.ground[view];
        if g.1 > 0 {
            pass.set_bind_group(1, textures, &[]);
            pass.set_pipeline(&self.pipe);
            pass.set_vertex_buffer(0, g.0.slice(..));
            pass.draw_strip(0..4, 0..g.1);
        }
    }

    /// Draw them into a 2D view of `size` pixels (group 0 is bound).
    pub fn draw(
        &mut self,
        d: &wgpu::Device,
        q: &crate::uploads::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        textures: &wgpu::BindGroup,
        view: usize,
        u: &View2DUniform,
        size: [u32; 2],
    ) {
        pass.set_bind_group(1, textures, &[]);
        self.pool(pass, &self.layers[UNDER]);
        // The wireframes in view, each with the edges big enough to see.
        let (a1, a2) = fio_editor::ViewKind::ALL[view].axes();
        let reach = [size[0] as f32 * 0.5 / u.zoom, size[1] as f32 * 0.5 / u.zoom];
        let mut visible: Vec<At> = Vec::new();
        let mut runs: Vec<(u32, usize, std::ops::Range<u32>)> = Vec::new();
        for p in &self.placed {
            if (p.centre[a1] - u.center[0]).abs() > reach[0] + p.half[a1]
                || (p.centre[a2] - u.center[1]).abs() > reach[1] + p.half[a2]
            {
                continue;
            }
            let (_, wire) = &self.edges[&p.model];
            let across = p.half[a1].max(p.half[a2]) * 2.0 * u.zoom;
            let shown = wire.shown(p.scale * u.zoom, across);
            let i = visible.len() as u32;
            visible.push(p.at);
            match runs.last_mut() {
                Some((m, n, r)) if *m == p.model && *n == shown => r.end = i + 1,
                _ => runs.push((p.model, shown, i..i + 1)),
            }
        }
        if !visible.is_empty() {
            let data: &[u8] = bytemuck::cast_slice(&visible);
            if data.len() as u64 > self.seen_in[view].size() {
                self.seen_in[view] = vertices(d, (data.len() as u64).next_power_of_two());
            }
            q.write_buffer(&self.seen_in[view], 0, data);
            pass.set_pipeline(&self.wire_pipe);
            pass.set_vertex_buffer(1, self.seen_in[view].slice(..));
            for (model, shown, r) in runs {
                pass.set_vertex_buffer(0, self.edges[&model].0.slice(..));
                pass.draw_lines(0..shown as u32 * 2, r);
            }
        }
        self.pool(pass, &self.layers[BODY]);
        self.pool(pass, &self.layers[OVER]);
        self.pool(pass, &self.pairs);
        if self.show_links {
            self.pool(pass, &self.links);
            if self.travel.is_some() && self.links.len > 0 {
                pass.set_pipeline(&self.travel_pipe);
                pass.draw_list(0..12, 0..self.links.len);
            }
        }
    }
}

const SHADER: &str = r#"
struct V { cz: vec4<f32>, sg: vec4<f32>, minor: vec4<f32>, major: vec4<f32>, origin: vec4<f32>, m: vec4<f32> };
@group(0) @binding(0) var<uniform> v: V;
@group(1) @binding(0) var tex64: texture_2d_array<f32>;
@group(1) @binding(1) var tex128: texture_2d_array<f32>;
@group(1) @binding(2) var tex256: texture_2d_array<f32>;
@group(1) @binding(3) var tex512: texture_2d_array<f32>;
@group(1) @binding(4) var tex1024: texture_2d_array<f32>;
@group(1) @binding(5) var tex2048: texture_2d_array<f32>;
@group(1) @binding(8) var samp: sampler;
@group(1) @binding(9) var tex_map: texture_2d<u32>;
fn tex_slot(id: u32) -> u32 { return textureLoad(tex_map, vec2<u32>(id & 255u, id >> 8u), 0).x; }

// A world vector on the view's axes (m.x: 0 top, 1 front, 2 side).
fn axes(w: vec3<f32>) -> vec2<f32> {
    if (v.m.x < 0.5) { return w.xz; }
    if (v.m.x < 1.5) { return w.xy; }
    return w.zy;
}
fn to_px(w: vec3<f32>) -> vec2<f32> {
    return v.sg.xy * 0.5 + (axes(w) - v.cz.xy) * v.cz.z * vec2<f32>(1.0, v.cz.w) + 0.5;
}
fn clip(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p.x / v.sg.x * 2.0 - 1.0, 1.0 - p.y / v.sg.y * 2.0, 0.0, 1.0);
}

@vertex fn wire_vs(@location(0) p: vec3<f32>, @location(1) x: vec3<f32>, @location(2) y: vec3<f32>,
                   @location(3) z: vec3<f32>, @location(4) t: vec3<f32>) -> @builtin(position) vec4<f32> {
    return clip(to_px(x * p.x + y * p.y + z * p.z + t));
}
@fragment fn wire_fs() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 1.0, 1.0, 100.0 / 255.0);
}

struct O {
    @builtin(position) pos: vec4<f32>,
    @location(0) c: vec4<f32>,
    // Pixels from the shape's middle (along and across a line).
    @location(1) at: vec2<f32>,
    // Half extents in pixels, pen width, 0.
    @location(2) @interpolate(flat) half: vec4<f32>,
    @location(3) @interpolate(flat) kind: u32,
    @location(4) @interpolate(flat) tex: u32,
};
@vertex fn mark_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec4<f32>, @location(1) b: vec4<f32>,
                   @location(2) c: vec4<f32>, @location(3) k: vec2<u32>) -> O {
    var o: O;
    let shape = k.x & 0xffu;
    let s = v.m.y;
    o.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
    if (shape == 0u || (k.x & (0x1000u << u32(v.m.x))) == 0u) { return o; }
    o.c = c;
    o.kind = k.x;
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u)) * 2.0 - 1.0;
    let pa = to_px(a.xyz);
    if (shape == 12u) {
        // Between two heights and the ground's base.
        var p = select(a.xyz, b.xyz, (vi & 1u) == 1u);
        if (vi > 1u) { p.y = b.w; }
        o.pos = clip(to_px(p));
        return o;
    }
    // An animated link's arrow travels instead (travel_vs).
    if (shape == 2u && k.y == 1u && v.m.z >= 0.0) { return o; }
    let flip = vec2<f32>(1.0, v.cz.w);
    if (shape <= 4u) {
        // Lines and arrowheads: along, across.
        var pb = to_px(b.xyz);
        if (shape >= 3u) {
            let w = axes(b.xyz) * v.cz.z * flip;
            // As long as the vector is, at least `extra`; pointing at the
            // eye it is a dot.
            let whole = max(length(b.xyz) * v.cz.z, b.w * s) / max(length(b.xyz) * v.cz.z, 1e-6);
            pb = pa + w * whole;
        }
        var d = pb - pa;
        let l = length(d);
        if (l < 0.5) {
            if (shape == 2u || shape == 4u) { return o; }
            d = vec2<f32>(1.0, 0.0);
        } else { d = d / l; }
        let n = vec2<f32>(-d.y, d.x);
        if (shape == 1u || shape == 3u) {
            let w = max(a.w * s, 1.0);
            let h = vec2<f32>(l * 0.5, w * 0.5 + 0.5);
            o.half = vec4<f32>(h.x, w * 0.5, w, 0.0);
            o.at = corner * h;
            o.pos = clip((pa + pb) * 0.5 + d * o.at.x + n * o.at.y);
        } else {
            let head = a.w * s;
            // A triangle 30 degrees to each side, its tip on the end.
            let t = array<vec2<f32>, 4>(vec2<f32>(0.0, 0.0), vec2<f32>(-0.866, 0.5), vec2<f32>(-0.866, -0.5), vec2<f32>(-0.866, -0.5));
            o.pos = clip(pb + (d * t[vi].x + n * t[vi].y) * head);
        }
        return o;
    }
    var h = abs(axes(b.xyz)) * v.cz.z + b.w * s;
    if (shape == 5u || shape == 6u) { h = vec2<f32>(b.x * v.cz.z + b.w * s); }
    if (shape == 8u && k.y != 0u) { h.y = abs(axes(b.xyz)).y * v.cz.z + f32(k.y) / 16.0 * s; }
    let image = shape == 9u || shape == 13u;
    if (shape == 9u) { h = vec2<f32>(a.w, b.w) * s; }
    if (image) { o.tex = tex_slot(k.y); }
    let w = select(a.w * s, 0.0, image);
    o.half = vec4<f32>(h, max(w, 1.0), 0.0);
    // Room for the pen and a softened edge.
    let room = h + select(max(w, 1.0) * 0.5 + 1.0, 0.0, image);
    o.at = corner * room;
    o.pos = clip(pa + o.at);
    if (image) { o.at = corner; }
    return o;
}
// The arrows along an animated link, a quarter of it apart.
@vertex fn travel_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec4<f32>, @location(1) b: vec4<f32>,
                     @location(2) c: vec4<f32>, @location(3) k: vec2<u32>) -> O {
    var o: O;
    o.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
    if ((k.x & 0xffu) != 2u || k.y != 1u || v.m.z < 0.0) { return o; }
    let pa = to_px(a.xyz);
    let way = to_px(b.xyz) - pa;
    let l = length(way);
    if (l < 20.0 * v.m.y) { return o; }
    let d = way / l;
    let t = array<vec2<f32>, 3>(vec2<f32>(0.0, 0.0), vec2<f32>(-0.866, 0.5), vec2<f32>(-0.866, -0.5));
    let q = t[vi % 3u] * 8.0 * v.m.y;
    o.kind = k.x;
    o.c = vec4<f32>(c.rgb, 220.0 / 255.0);
    o.pos = clip(pa + way * fract(v.m.z + f32(vi / 3u) * 0.25) + d * q.x + vec2<f32>(-d.y, d.x) * q.y);
    return o;
}
// The gradients of a texture's place, in its picture's own texels: the
// side its square layer stretches counts for less (`textures::stretch_bits`).
fn fit_grad(id: u32, g: vec2<f32>) -> vec2<f32> {
    let n = f32(i32(id) >> 24u) / 16.0;
    return g * vec2<f32>(exp2(min(n, 0.0)), exp2(min(-n, 0.0)));
}
fn texel(uv: vec2<f32>, id: u32, ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let dx = fit_grad(id, ddx);
    let dy = fit_grad(id, ddy);
    let l = i32(id & 0xffffu);
    switch ((id >> 16u) & 0xffu) {
        case 0u: { return textureSampleGrad(tex64, samp, uv, l, dx, dy); }
        case 1u: { return textureSampleGrad(tex128, samp, uv, l, dx, dy); }
        case 2u: { return textureSampleGrad(tex256, samp, uv, l, dx, dy); }
        case 3u: { return textureSampleGrad(tex512, samp, uv, l, dx, dy); }
        case 4u: { return textureSampleGrad(tex1024, samp, uv, l, dx, dy); }
        default: { return textureSampleGrad(tex2048, samp, uv, l, dx, dy); }
    }
}
// Whether `x` pixels along a pen `w` wide is in a gap (DashLine 4 on 2
// off, DotLine 1 on 2 off).
fn gap(kind: u32, x: f32, w: f32) -> bool {
    let pen = (kind >> 8u) & 3u;
    if (pen == 0u) { return false; }
    let period = select(6.0, 3.0, pen == 2u) * w;
    return x - floor(x / period) * period >= select(4.0, 1.0, pen == 2u) * w;
}
@fragment fn mark_fs(i: O) -> @location(0) vec4<f32> {
    let uv = i.at * 0.5 + 0.5;
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let shape = i.kind & 0xffu;
    let w = i.half.z;
    var cover = 1.0;
    switch (shape) {
        case 1u, 3u: {
            if (gap(i.kind, i.at.x + i.half.x, w)) { discard; }
            cover = clamp(w * 0.5 + 0.5 - abs(i.at.y), 0.0, 1.0);
        }
        case 5u: { cover = clamp(i.half.x + 0.5 - length(i.at), 0.0, 1.0); }
        case 6u: {
            let r = length(i.at);
            if (gap(i.kind, (atan2(i.at.y, i.at.x) + 3.14159265) * i.half.x, w)) { discard; }
            cover = clamp(w * 0.5 + 0.5 - abs(r - i.half.x), 0.0, 1.0);
        }
        case 7u: { if (any(abs(i.at) > i.half.xy)) { discard; } }
        case 8u: {
            let e = abs(i.at) - i.half.xy;
            let on = abs(e) <= vec2<f32>(w * 0.5);
            if (any(e > vec2<f32>(w * 0.5)) || !any(on)) { discard; }
            let along = select(i.at.y + i.half.y, i.at.x + i.half.x, on.y);
            if (gap(i.kind, along, w)) { discard; }
        }
        case 9u, 13u: {
            let t = texel(uv, i.tex, dx, dy);
            return vec4<f32>(t.rgb * i.c.rgb, t.a * i.c.a);
        }
        case 10u: { cover = clamp(i.half.x + 0.5 - abs(i.at.x) - abs(i.at.y), 0.0, 1.0); }
        case 11u: {
            let p = abs(i.at);
            if (any(p > i.half.xy + 0.5)) { discard; }
            cover = clamp(w * 0.5 + 0.5 - min(p.x, p.y), 0.0, 1.0);
        }
        default: {}
    }
    return vec4<f32>(i.c.rgb, i.c.a * cover);
}
"#;
