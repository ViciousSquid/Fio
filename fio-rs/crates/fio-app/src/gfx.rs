//! wgpu renderer. The scene's pools (`fio_app::scene`) live in GPU buffers
//! updated by sub-range; each view (3D, Top, Front, Side) renders into its
//! own offscreen target, shown as an egui image, and is drawn again only
//! when its camera, its size or the scene changed: an idle editor frame
//! re-renders no view and uploads nothing. Then egui onto the surface.

use fio_app::scene::{Pool, Scene, Uploads};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use winit::window::Window;

/// Classic dark background (placeholder: no Classic palette exists in Rust yet).
pub const CLASSIC_BG: wgpu::Color = wgpu::Color {
    r: 0.08,
    g: 0.09,
    b: 0.11,
    a: 1.0,
};
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// egui samples user textures as Rgba8Unorm.
const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Brush textures are sampled as stored (no sRGB decode), as Python's
/// `GL_RGBA` textures are.
const TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The 3D view's shader: Classic's `textured.frag` / `lit.frag`. A face is
/// its texture (layer `layer` of the brush texture array) times its colour
/// (white for a textured brush; an untextured one is its colour on the
/// white layer); lit as Python lights it: `(0.1 + ambient) * base` plus, for
/// each point light in range, `diff * colour * intensity * (1 - d / r)^2 *
/// base`; then distance fog. Texels under 0.1 alpha are discarded.
///
/// Face bits: `FACE_NODRAW` faces are dropped when `cam.w` is set (Play, or
/// Filter > Nodraw off), their vertices all landing on one point so they
/// rasterise nothing and the mesh never changes; `FACE_UNLIT` (the entity
/// markers) is the colour as it is.
const SHADER: &str = r#"
struct U { vp: mat4x4<f32>, cam: vec4<f32>, fog: vec4<f32>, fog_col: vec4<f32>, ambient: vec4<f32>,
           grid0: vec4<f32>, grid1: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(1) @binding(0) var tex64: texture_2d_array<f32>;
@group(1) @binding(1) var tex128: texture_2d_array<f32>;
@group(1) @binding(2) var tex256: texture_2d_array<f32>;
@group(1) @binding(3) var tex512: texture_2d_array<f32>;
@group(1) @binding(4) var tex1024: texture_2d_array<f32>;
@group(1) @binding(5) var tex2048: texture_2d_array<f32>;
@group(1) @binding(8) var samp: sampler;
struct Lights { l: array<vec4<f32>, 512> };
@group(2) @binding(0) var<uniform> lights: Lights;
// The light grid (`fio_app::lightgrid`): world-space cells, four words
// of light bits each, `[layer][z][x]`. `u.grid0` is its low corner and one
// over a cell's side, `u.grid1` one over a layer's height, the cells
// across and the layers.
@group(2) @binding(1) var<storage, read> cells: array<vec4<u32>>;
struct VO {
    @builtin(position) pos: vec4<f32>,
    @location(0) n: vec3<f32>,
    @location(1) c: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) tex_id: u32,
    @location(4) @interpolate(flat) unlit: u32,
    @location(5) wp: vec3<f32>,
};
@vertex fn vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec3<f32>,
              @location(3) bits: f32, @location(4) uv: vec2<f32>, @location(5) layer: f32) -> VO {
    var o: VO;
    o.pos = u.vp * vec4<f32>(p, 1.0); o.n = n; o.c = c; o.uv = uv; o.wp = p;
    o.tex_id = u32(layer + 0.5);
    o.unlit = select(0u, 1u, bits > 1.5);
    if (abs(bits - 1.0) < 0.5 && u.cam.w > 0.5) { o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0); }
    return o;
}
@fragment fn fs(i: VO) -> @location(0) vec4<f32> {
    // The texture id: its size class (bucket) and layer. Gradients are
    // taken here, in uniform control flow, for the per-bucket samples.
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    let l = i32(i.tex_id & 0xffffu);
    var t: vec4<f32>;
    switch (i.tex_id >> 16u) {
        case 0u: { t = textureSampleGrad(tex64, samp, i.uv, l, dx, dy); }
        case 1u: { t = textureSampleGrad(tex128, samp, i.uv, l, dx, dy); }
        case 2u: { t = textureSampleGrad(tex256, samp, i.uv, l, dx, dy); }
        case 3u: { t = textureSampleGrad(tex512, samp, i.uv, l, dx, dy); }
        case 4u: { t = textureSampleGrad(tex1024, samp, i.uv, l, dx, dy); }
        default: { t = textureSampleGrad(tex2048, samp, i.uv, l, dx, dy); }
    }
    if (i.unlit == 1u) { return vec4<f32>(i.c, 1.0); }
    if (t.a < 0.1) { discard; }
    let base = t.rgb * i.c;
    let norm = normalize(i.n);
    var r = (vec3<f32>(0.1) + u.ambient.xyz) * base;
    // This fragment's cell: only its lights are walked, lowest first, so
    // the sum is the full loop's with its zero terms left out.
    let n = i32(u.grid1.y);
    let g = floor((i.wp - u.grid0.xyz) * vec3<f32>(u.grid0.w, u.grid1.x, u.grid0.w));
    let gx = clamp(i32(g.x), 0, n - 1);
    let gy = clamp(i32(g.y), 0, i32(u.grid1.z) - 1);
    let gz = clamp(i32(g.z), 0, n - 1);
    let cell = cells[(gy * n + gz) * n + gx];
    for (var word = 0u; word < 4u; word++) {
      var bits = cell[word];
      while (bits != 0u) {
        let k = i32(word * 32u + firstTrailingBit(bits));
        bits = bits & (bits - 1u);
        let a = lights.l[4 * k];
        let b = lights.l[4 * k + 1];
        let shape = lights.l[4 * k + 3];
        var to = a.xyz - i.wp;
        var colour = b.rgb;
        if (shape.w > 0.0) {
            // A light volume (fioToLight, fioVolumeFalloff): lit from its
            // source with no fall-off, as bright as the fragment's place
            // in its box makes it (VOLUME_EDGE 16 past its faces).
            let sd = length(to);
            to = select(vec3<f32>(0.0, 0.001, 0.0), to * (0.001 / sd), sd > 0.0);
            let off = i.wp - lights.l[4 * k + 2].xyz;
            let h = max(shape.xyz, vec3<f32>(1.0));
            let past = clamp((abs(off) - h) / 16.0, vec3<f32>(0.0), vec3<f32>(1.0));
            let inside = 1.0 - past * past * (3.0 - 2.0 * past);
            var fall = inside.x * inside.y * inside.z;
            if (shape.w < 1.5 && fall > 0.0) {
                let p = min(abs(off) / h, vec3<f32>(1.0));
                let left = clamp(1.0 - dot(p, p) / 3.0, 0.0, 1.0);
                fall = fall * left * left;
            }
            colour = colour * fall;
        }
        let d2 = dot(to, to);
        if (d2 < b.w * b.w) {
            let d = sqrt(d2);
            let diff = max(dot(norm, to / max(d, 1e-6)), 0.0);
            var att = 1.0 - d / b.w;
            att = att * att;
            r += diff * colour * a.w * att * base;
        }
      }
    }
    var f = 0.0;
    if (u.fog.w > 0.5) {
        let d = length(i.wp - u.cam.xyz);
        f = clamp((d - u.fog.x) / max(u.fog.y - u.fog.x, 1e-4), 0.0, 1.0);
        if (u.fog.z > 0.0) {
            let e = u.fog.z * max(d - u.fog.x, 0.0);
            f = max(f, clamp(1.0 - exp(-e * e), 0.0, 1.0));
        }
    }
    return vec4<f32>(mix(r, u.fog_col.rgb, f), t.a);
}
"#;

/// Lights the shader takes (`MAX_LIGHTS`).
pub const MAX_LIGHTS: usize = 128;

/// Classic's view-distance defaults (`engine/view_distance.py`): fog on,
/// this colour (also the 3D view's clear colour, so geometry dissolves
/// into the background), from 0.60 to 0.92 of the view distance (4096),
/// no density, no ambient.
pub const FOG_COLOUR: [f32; 3] = [0.10, 0.10, 0.15];
pub const VIEW_DISTANCE: f32 = 4096.0;

/// The 2D views: a grid computed per pixel, translucent silhouette fills
/// and instanced segments (outlines; a == b gives a square marker),
/// following QPainter's aliased conventions (a 1px line at x lights the
/// pixel column x; square caps).
const SHADER_2D: &str = r#"
struct V { cz: vec4<f32>, sg: vec4<f32>, minor: vec4<f32>, major: vec4<f32>, origin: vec4<f32> };
@group(0) @binding(0) var<uniform> v: V;
// World (view axes) -> target pixels (top-left origin, y down).
fn to_px(w: vec2<f32>) -> vec2<f32> {
    return v.sg.xy * 0.5 + (w - v.cz.xy) * v.cz.z * vec2<f32>(1.0, v.cz.w);
}
fn px_clip(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p.x / v.sg.x * 2.0 - 1.0, 1.0 - p.y / v.sg.y * 2.0, 0.0, 1.0);
}
struct FO { @builtin(position) pos: vec4<f32>, @location(0) c: vec4<f32> };
@vertex fn fill_vs(@location(0) p: vec2<f32>, @location(1) c: vec4<f32>) -> FO {
    var o: FO; o.pos = px_clip(to_px(p) + 0.5); o.c = c; return o;
}
@vertex fn seg_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec2<f32>, @location(1) b: vec2<f32>,
                  @location(2) c: vec4<f32>, @location(3) w: f32) -> FO {
    let pa = to_px(a) + 0.5;
    let pb = to_px(b) + 0.5;
    var d = pb - pa;
    let l = length(d);
    if (l < 1e-4) { d = vec2<f32>(1.0, 0.0); } else { d = d / l; }
    let n = vec2<f32>(-d.y, d.x);
    let h = w * 0.5;
    var ends = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    var sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    let base = select(pa - d * h, pb + d * h, ends[vi] > 0.5);
    var o: FO; o.pos = px_clip(base + n * h * sides[vi]); o.c = c; return o;
}
@fragment fn colour_fs(i: FO) -> @location(0) vec4<f32> { return i.c; }

@vertex fn grid_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) / 2) * 4.0 - 1.0;
    let y = f32(i32(vi) % 2) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}
fn grid_colour(k: f32) -> vec4<f32> {
    if (k == 0.0) { return v.origin; }
    if (abs(k) % 8.0 == 0.0) { return v.major; }
    return v.minor;
}
@fragment fn grid_fs(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
    let g = v.sg.z;
    let cell = floor(fc.xy);
    let w = v.cz.xy + (fc.xy - v.sg.xy * 0.5) / v.cz.z * vec2<f32>(1.0, v.cz.w);
    // Rows are drawn after columns in View2D.draw_grid: they win.
    let ky = round(w.y / g);
    if (floor(to_px(vec2<f32>(0.0, ky * g)).y) == cell.y) { return grid_colour(ky); }
    let kx = round(w.x / g);
    if (floor(to_px(vec2<f32>(kx * g, 0.0)).x) == cell.x) { return grid_colour(kx); }
    discard;
}
"#;

fn bytes(f: &[f32]) -> &[u8] {
    bytemuck::cast_slice(f)
}

/// One 2D view's camera and look, as the shader reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View2DUniform {
    pub center: [f32; 2],
    /// Pixels per world unit (physical pixels).
    pub zoom: f32,
    /// -1 when world up is screen up.
    pub ysign: f32,
    /// Grid spacing in world units; 0 hides the grid.
    pub grid: f32,
    pub background: [f32; 4],
    pub minor: [f32; 4],
    pub major: [f32; 4],
    pub origin: [f32; 4],
}

/// A view to (re)render this frame into target `slot` (0: 3D; 1..=3: 2D).
pub enum ViewJob {
    D3(Camera),
    D2 {
        slot: usize,
        pool: usize,
        u: View2DUniform,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Vertical field of view in degrees (Classic Play: 90).
    pub fov_y: f32,
    /// Near plane (Classic: 0.1).
    pub near: f32,
}

impl Camera {
    pub fn forward(&self) -> [f32; 3] {
        let (sy, cy, sp, cp) = (
            self.yaw.sin(),
            self.yaw.cos(),
            self.pitch.sin(),
            self.pitch.cos(),
        );
        [cy * cp, sp, sy * cp]
    }
    /// Right and up unit vectors of the view.
    pub fn basis(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let f = self.forward();
        let norm = |v: [f32; 3]| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
            [v[0] / l, v[1] / l, v[2] / l]
        };
        let cross = |a: [f32; 3], b: [f32; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let s = norm(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(s, f);
        (f, s, u)
    }
    /// World-space ray direction through normalised device coords (-1..1, y up).
    pub fn ray(&self, ndc: [f32; 2], aspect: f32) -> [f32; 3] {
        let (f, s, u) = self.basis();
        let t = (self.fov_y.to_radians() / 2.0).tan();
        let (a, b) = (ndc[0] * t * aspect, ndc[1] * t);
        [
            f[0] + s[0] * a + u[0] * b,
            f[1] + s[1] * a + u[1] * b,
            f[2] + s[2] * a + u[2] * b,
        ]
    }
    /// Column-major view-projection (right-handed, Y up, depth 0..1).
    fn view_proj(&self, aspect: f32, far: f32) -> [f32; 16] {
        let (f, s, u) = self.basis();
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let e = self.pos;
        let view = [
            s[0],
            u[0],
            -f[0],
            0.0,
            s[1],
            u[1],
            -f[1],
            0.0,
            s[2],
            u[2],
            -f[2],
            0.0,
            -dot(s, e),
            -dot(u, e),
            dot(f, e),
            1.0,
        ];
        let (near, t) = (self.near, (self.fov_y.to_radians() / 2.0).tan());
        let proj = [
            1.0 / (t * aspect),
            0.0,
            0.0,
            0.0,
            0.0,
            1.0 / t,
            0.0,
            0.0,
            0.0,
            0.0,
            far / (near - far),
            -1.0,
            0.0,
            0.0,
            near * far / (near - far),
            0.0,
        ];
        let mut out = [0.0f32; 16];
        for c in 0..4 {
            for r in 0..4 {
                out[c * 4 + r] = (0..4).map(|k| proj[k * 4 + r] * view[c * 4 + k]).sum();
            }
        }
        out
    }
}

/// A frame read back from the window surface (RGBA8, tightly packed).
pub struct Capture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Capture {
    /// (unique colours, fraction of pixels differing from pixel (0,0)).
    pub fn stats(&self) -> (usize, f32) {
        let mut set = std::collections::HashSet::new();
        let first = [self.rgba[0], self.rgba[1], self.rgba[2]];
        let mut diff = 0usize;
        for px in self.rgba.chunks_exact(4) {
            let p = [px[0], px[1], px[2]];
            set.insert(p);
            diff += (p != first) as usize;
        }
        (set.len(), diff as f32 / (self.rgba.len() / 4).max(1) as f32)
    }
    /// Binary PPM (P6), viewable and convertible everywhere.
    pub fn write_ppm(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut out = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        out.reserve(self.rgba.len() / 4 * 3);
        for px in self.rgba.chunks_exact(4) {
            out.extend_from_slice(&px[..3]);
        }
        std::fs::write(path, out)
    }
}

struct Target {
    size: [u32; 2],
    view: wgpu::TextureView,
    depth: Option<wgpu::TextureView>,
    id: egui::TextureId,
    /// What the target holds (a hash of camera, size and scene generation).
    drawn: Option<u64>,
}

/// A GPU copy of one scene pool.
struct GpuPool {
    buf: wgpu::Buffer,
    len: u32,
    usage: wgpu::BufferUsages,
    /// The element ranges the last sync wrote (the whole pool on a full
    /// upload).
    changed: Vec<std::ops::Range<usize>>,
}

impl GpuPool {
    fn new(device: &wgpu::Device, usage: wgpu::BufferUsages) -> Self {
        GpuPool {
            buf: buffer(device, 4, usage),
            len: 0,
            usage,
            changed: Vec::new(),
        }
    }

    /// Upload what changed: the dirty ranges, or everything when the pool
    /// was rebuilt or outgrew the buffer (which grows geometrically).
    /// Returns the bytes written.
    fn sync<T: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pool: &mut Pool<T>,
    ) -> usize {
        let elem = std::mem::size_of::<T>();
        self.changed.clear();
        let ups = pool.take_uploads();
        if ups == Uploads::None {
            return 0;
        }
        let need = (pool.data.len() * elem) as u64;
        let mut full = ups == Uploads::Full;
        if need > self.buf.size() {
            self.buf = buffer(device, need.next_power_of_two(), self.usage);
            full = true;
        }
        self.len = pool.data.len() as u32;
        let all: &[u8] = bytemuck::cast_slice(&pool.data);
        if full {
            if !all.is_empty() {
                queue.write_buffer(&self.buf, 0, all);
            }
            self.changed.push(0..pool.data.len());
            return all.len();
        }
        let mut n = 0;
        if let Uploads::Ranges(rs) = ups {
            for r in rs {
                let (a, b) = (r.start * elem, r.end * elem);
                // write_buffer wants 4-byte multiples: every element is.
                queue.write_buffer(&self.buf, a as u64, &all[a..b]);
                self.changed.push(r);
                n += b - a;
            }
        }
        n
    }
}

pub struct Gfx {
    surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pub egui: egui_wgpu::Renderer,
    pipeline: wgpu::RenderPipeline,
    fill_pipe: wgpu::RenderPipeline,
    seg_pipe: wgpu::RenderPipeline,
    grid_pipe: wgpu::RenderPipeline,
    /// Uniforms: [0] the 3D view, [1..=3] the 2D views.
    ubufs: Vec<wgpu::Buffer>,
    binds: Vec<wgpu::BindGroup>,
    tris: GpuPool,
    fills: [GpuPool; 3],
    segs: [GpuPool; 3],
    overlay: [GpuPool; 3],
    targets: [Option<Target>; 4],
    /// egui texture updates not yet applied (kept across a lost frame).
    pending: egui::TexturesDelta,
    tex_layout: wgpu::BindGroupLayout,
    textures: TexArray,
    light_buf: wgpu::Buffer,
    light_bind: wgpu::BindGroup,
    /// `scene.lights_version` last packed, and how many lights that gave.
    lights_seen: Option<u64>,
    light_count: usize,
    light_layout: wgpu::BindGroupLayout,
    /// The light grid's uniform rows and its cells (built when the lights
    /// change, never per frame).
    grid_params: [f32; 8],
    cull: Cull,
    cluster_buf: wgpu::Buffer,
    pub far: f32,
    /// Drop nodraw faces in the 3D view (Play, or Filter > Nodraw off).
    pub hide_nodraw: bool,
    /// Bytes uploaded / views rendered by the last frame (status bar).
    pub uploaded_last: usize,
    pub views_drawn_last: usize,
    /// The adapter in use (`--bench` reports it).
    pub adapter_info: wgpu::AdapterInfo,
}

/// GPU chunk culling of the triangle table (`fio_app::cull`).
struct Cull {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    planes: wgpu::Buffer,
    bounds: wgpu::Buffer,
    args: wgpu::Buffer,
    bind: wgpu::BindGroup,
    cpu: fio_app::cull::ChunkBounds,
    /// Chunks the buffers hold room for.
    capacity: usize,
}

impl Cull {
    fn new(device: &wgpu::Device) -> Cull {
        let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cull"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform),
                entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
                entry(2, wgpu::BufferBindingType::Storage { read_only: false }),
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cull"),
            source: wgpu::ShaderSource::Wgsl(fio_app::cull::CULL_SHADER.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cull"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cull"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("cull"),
            compilation_options: Default::default(),
            cache: None,
        });
        let planes = buffer(device, 112, wgpu::BufferUsages::UNIFORM);
        let (bounds, args, bind) = Self::buffers(device, &layout, &planes, 64);
        Cull { pipeline, layout, planes, bounds, args, bind, cpu: Default::default(), capacity: 64 }
    }

    fn buffers(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        planes: &wgpu::Buffer,
        chunks: usize,
    ) -> (wgpu::Buffer, wgpu::Buffer, wgpu::BindGroup) {
        let bounds = buffer(device, (chunks * 32) as u64, wgpu::BufferUsages::STORAGE);
        let args = buffer(device, (chunks * 16) as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT);
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cull"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: planes.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: bounds.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: args.as_entire_binding() },
            ],
        });
        (bounds, args, bind)
    }

    /// Re-derive the boxes of the chunks the triangle table's last sync
    /// wrote, and upload them. Returns the bytes written.
    fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[fio_app::mapview::Vertex], changed: &[std::ops::Range<usize>]) -> usize {
        if changed.is_empty() && data.len().div_ceil(fio_app::cull::CHUNK_VERTS) == self.cpu.rows.len() {
            return 0;
        }
        let mut dirty = self.cpu.update(data, changed);
        let n = self.cpu.rows.len();
        if n > self.capacity {
            self.capacity = n.next_power_of_two();
            (self.bounds, self.args, self.bind) = Self::buffers(device, &self.layout, &self.planes, self.capacity);
            dirty = 0..n;
        }
        if dirty.is_empty() {
            return 0;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.cpu.rows[dirty.clone()]);
        queue.write_buffer(&self.bounds, (dirty.start * 32) as u64, bytes);
        bytes.len()
    }

    fn chunks(&self) -> u32 {
        self.cpu.rows.len() as u32
    }

    /// Record the culling pass for view-projection `vp`.
    fn record(&self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, vp: &[f32; 16]) {
        let n = self.chunks();
        let mut u: Vec<f32> = fio_app::cull::planes_of(vp).iter().flatten().copied().collect();
        u.extend([f32::from_bits(n), 0.0, 0.0, 0.0]);
        queue.write_buffer(&self.planes, 0, bytes(&u));
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("cull"), timestamp_writes: None });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.dispatch_workgroups(n.div_ceil(64), 1, 1);
    }
}

/// One size class of brush textures on the GPU: an RGBA8 2D array of
/// `side`-square layers with full mip chains, grown by doubling (old layers
/// copied on the GPU).
struct Bucket {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    capacity: u32,
    side: u32,
}

impl Bucket {
    fn new(device: &wgpu::Device, side: u32, capacity: u32) -> Bucket {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("brush textures"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: capacity },
            mip_level_count: fio_app::textures::mips_of(side),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEXTURE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Bucket { tex, view, capacity, side }
    }
}

/// The brush textures on the GPU: one array per size class
/// (`textures::BUCKETS`), each made when its first texture arrives (an
/// unused class binds a 1 x 1 placeholder). Layers are uploaded once, as
/// the texture table adds them, and their CPU copies dropped.
pub struct TexArray {
    buckets: Vec<Option<Bucket>>,
    placeholder: wgpu::TextureView,
    sampler: wgpu::Sampler,
    anisotropy: u16,
    pub bind: wgpu::BindGroup,
}

impl TexArray {
    fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        let mut entries: Vec<wgpu::BindGroupLayoutEntry> = (0..fio_app::textures::BUCKETS.len() as u32)
            .map(|b| wgpu::BindGroupLayoutEntry {
                binding: b,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            })
            .collect();
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: SAMPLER_BINDING,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("textures"), entries: &entries })
    }

    /// Repeat, trilinear, and `anisotropy` anisotropic filtering (Classic's
    /// `surface_anisotropy`; 1 for none).
    fn sampler(device: &wgpu::Device, anisotropy: u16) -> wgpu::Sampler {
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("brush textures"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: anisotropy.clamp(1, 16),
            ..Default::default()
        })
    }

    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> TexArray {
        let anisotropy = fio_app::settings::classic_anisotropy(0);
        let sampler = Self::sampler(device, anisotropy);
        let placeholder = Bucket::new(device, 1, 1).view;
        let buckets: Vec<Option<Bucket>> = (0..fio_app::textures::BUCKETS.len()).map(|_| None).collect();
        let bind = Self::bind_group(device, layout, &buckets, &placeholder, &sampler);
        TexArray { buckets, placeholder, sampler, bind, anisotropy }
    }

    fn bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        buckets: &[Option<Bucket>],
        placeholder: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        let mut entries: Vec<wgpu::BindGroupEntry> = buckets
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: wgpu::BindingResource::TextureView(b.as_ref().map_or(placeholder, |b| &b.view)),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry { binding: SAMPLER_BINDING, resource: wgpu::BindingResource::Sampler(sampler) });
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("textures"), layout, entries: &entries })
    }

    /// Upload the layers `t` added since the last call, making or growing
    /// their buckets first. Returns the bytes uploaded.
    fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, t: &mut fio_app::textures::Textures) -> usize {
        use fio_app::textures::{mips_of, BUCKETS, MAX_LAYERS};
        if t.uploaded == t.layers.len() {
            return 0;
        }
        // How many layers each bucket needs, then make room once.
        let mut need = vec![0u32; BUCKETS.len()];
        for l in &t.layers[t.uploaded..] {
            need[l.bucket] = need[l.bucket].max(l.index + 1);
        }
        let mut rebound = false;
        let mut enc: Option<wgpu::CommandEncoder> = None;
        for (b, &n) in need.iter().enumerate() {
            let have = self.buckets[b].as_ref().map_or(0, |k| k.capacity);
            if n <= have {
                continue;
            }
            let cap = n.next_power_of_two().clamp(4, MAX_LAYERS);
            let grown = Bucket::new(device, BUCKETS[b], cap);
            if let Some(old) = &self.buckets[b] {
                let e = enc.get_or_insert_with(|| device.create_command_encoder(&Default::default()));
                for mip in 0..mips_of(old.side) {
                    let side = (old.side >> mip).max(1);
                    e.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo { texture: &old.tex, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        wgpu::TexelCopyTextureInfo { texture: &grown.tex, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        wgpu::Extent3d { width: side, height: side, depth_or_array_layers: old.capacity },
                    );
                }
            }
            self.buckets[b] = Some(grown);
            rebound = true;
        }
        if let Some(e) = enc {
            queue.submit([e.finish()]);
        }
        let mut bytes = 0;
        for l in &mut t.layers[t.uploaded..] {
            let bucket = self.buckets[l.bucket].as_ref().expect("made above");
            for (mip, px) in l.mips.iter().enumerate() {
                let side = (bucket.side >> mip).max(1);
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &bucket.tex,
                        mip_level: mip as u32,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: l.index },
                        aspect: wgpu::TextureAspect::All,
                    },
                    px,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 4), rows_per_image: Some(side) },
                    wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
                );
                bytes += px.len();
            }
            // On the GPU now; a growth copies it there.
            l.mips = Vec::new();
        }
        t.uploaded = t.layers.len();
        if rebound {
            self.bind = Self::bind_group(device, layout, &self.buckets, &self.placeholder, &self.sampler);
        }
        bytes
    }
}

/// The texture bind group's sampler binding (after the buckets').
const SAMPLER_BINDING: u32 = 8;

fn make_tex(
    device: &wgpu::Device,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn light_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    lights: &wgpu::Buffer,
    clusters: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("lights"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: lights.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: clusters.as_entire_binding() },
        ],
    })
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size.max(4),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn hash_f32(h: &mut std::collections::hash_map::DefaultHasher, f: &[f32]) {
    for x in f {
        x.to_bits().hash(h);
    }
}

impl Gfx {
    pub fn new(window: Arc<Window>) -> Self {
        let size = window.inner_size();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window).expect("surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("surface config");
        // egui wants a gamma-space (non-sRGB) target.
        let caps = surface.get_capabilities(&adapter);
        if let Some(f) = caps.formats.iter().find(|f| !f.is_srgb()) {
            config.format = *f;
        }
        config.usage |= wgpu::TextureUsages::COPY_SRC;
        surface.configure(&device, &config);

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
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
        let mut ubufs = Vec::new();
        let mut binds = Vec::new();
        for size in [160u64, 80, 80, 80] {
            let ub = buffer(&device, size, wgpu::BufferUsages::UNIFORM);
            binds.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ub.as_entire_binding(),
                }],
            }));
            ubufs.push(ub);
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        // The 3D view also binds the brush textures (group 1).
        let tex_layout = TexArray::layout(&device);
        let textures = TexArray::new(&device, &tex_layout);
        // ... and the point lights (group 2).
        let light_buf = buffer(&device, (MAX_LIGHTS * 64) as u64, wgpu::BufferUsages::UNIFORM);
        let light_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lights"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let cluster_buf = buffer(&device, 16, wgpu::BufferUsages::STORAGE);
        let cull = Cull::new(&device);
        let light_bind = light_bind_group(&device, &light_layout, &light_buf, &cluster_buf);
        let layout3d = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl), Some(&tex_layout), Some(&light_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("map"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let shader2 = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("2d"),
            source: wgpu::ShaderSource::Wgsl(SHADER_2D.into()),
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32, 4 => Float32x2, 5 => Float32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("map"),
            layout: Some(&layout3d),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<fio_app::mapview::Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(SCENE_FORMAT.into())],
            }),
            // Back faces culled, as Classic culls them (renderer.py): from
            // inside a marker box or a brush, its far side is not drawn.
            primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let blend = [Some(wgpu::ColorTargetState {
            format: SCENE_FORMAT,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pipe2 = |label: &str, vs: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader2,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader2,
                    entry_point: Some(if vs == "grid_vs" {
                        "grid_fs"
                    } else {
                        "colour_fs"
                    }),
                    compilation_options: Default::default(),
                    targets: &blend,
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let fill_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        let fill_pipe = pipe2(
            "fill2d",
            "fill_vs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 24,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &fill_attrs,
            })],
        );
        let seg_attrs =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32];
        let seg_pipe = pipe2(
            "seg2d",
            "seg_vs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 36,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &seg_attrs,
            })],
        );
        let grid_pipe = pipe2("grid2d", "grid_vs", &[]);
        let egui = egui_wgpu::Renderer::new(
            &device,
            config.format,
            egui_wgpu::RendererOptions::default(),
        );
        let vtx = wgpu::BufferUsages::VERTEX;
        let tris = GpuPool::new(&device, vtx);
        let fills = std::array::from_fn(|_| GpuPool::new(&device, vtx));
        let segs = std::array::from_fn(|_| GpuPool::new(&device, vtx));
        let overlay = std::array::from_fn(|_| GpuPool::new(&device, vtx));
        Self {
            surface,
            device,
            queue,
            config,
            egui,
            pipeline,
            fill_pipe,
            seg_pipe,
            grid_pipe,
            ubufs,
            binds,
            tris,
            fills,
            segs,
            overlay,
            targets: [None, None, None, None],
            pending: Default::default(),
            tex_layout,
            textures,
            light_buf,
            light_bind,
            lights_seen: None,
            light_count: 0,
            light_layout,
            grid_params: fio_app::lightgrid::LightGrid::default().params(),
            cull,
            cluster_buf,
            // Classic's far plane is the view distance (fog is full by then).
            far: VIEW_DISTANCE,
            hide_nodraw: false,
            uploaded_last: 0,
            views_drawn_last: 0,
            adapter_info: adapter.get_info(),
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
    }

    /// Upload what the scene changed since the last call (nothing on an
    /// idle frame).
    pub fn apply(&mut self, scene: &mut Scene) {
        let (d, q) = (&self.device, &self.queue);
        let p = &mut scene.pools;
        let mut n = self.tris.sync(d, q, &mut p.tris);
        n += self.cull.sync(d, q, &p.tris.data, &self.tris.changed);
        if let Some(t) = scene.textures.as_mut() {
            n += self.textures.sync(d, q, &self.tex_layout, t);
        }
        // The lights, packed only when one changed: the first MAX_LIGHTS
        // enabled ones in slot order (the editor's whole light list).
        if self.lights_seen != Some(scene.lights_version) {
            self.lights_seen = Some(scene.lights_version);
            let packed: Vec<f32> = scene.lights.iter().flatten().take(MAX_LIGHTS).flatten().copied().collect();
            self.light_count = packed.len() / 16;
            // The light grid, from the same rows.
            let reach: Vec<_> = packed
                .chunks_exact(16)
                .map(|r| fio_app::lightgrid::reach_of(r.try_into().expect("16 floats")))
                .collect();
            let grid = fio_app::lightgrid::LightGrid::build(&reach);
            self.grid_params = grid.params();
            let data: &[u8] = bytemuck::cast_slice(&grid.masks);
            if data.len() as u64 > self.cluster_buf.size() {
                self.cluster_buf = buffer(d, (data.len() as u64).next_power_of_two(), wgpu::BufferUsages::STORAGE);
                self.light_bind = light_bind_group(d, &self.light_layout, &self.light_buf, &self.cluster_buf);
            }
            q.write_buffer(&self.cluster_buf, 0, data);
            n += data.len();
            if !packed.is_empty() {
                q.write_buffer(&self.light_buf, 0, bytemuck::cast_slice(&packed));
                n += packed.len() * 4;
            }
        }
        for v in 0..3 {
            n += self.fills[v].sync(d, q, &mut p.fills[v]);
            n += self.segs[v].sync(d, q, &mut p.segs[v]);
            n += self.overlay[v].sync(d, q, &mut p.overlay[v]);
        }
        self.uploaded_last += n;
    }

    /// The egui texture view target `slot` renders into, sized `w`x`h`
    /// pixels (0: the 3D view, with depth; 1..=3: the 2D views).
    pub fn view_texture(&mut self, slot: usize, w: u32, h: u32) -> egui::TextureId {
        let (w, h) = (w.max(1), h.max(1));
        if let Some(t) = &self.targets[slot] {
            if t.size == [w, h] {
                return t.id;
            }
        }
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let view = make_tex(&self.device, w, h, SCENE_FORMAT, usage);
        let depth = (slot == 0).then(|| {
            make_tex(
                &self.device,
                w,
                h,
                DEPTH_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
        });
        // 2D views map texels 1:1 to screen pixels: nearest keeps lines crisp.
        let filter = if slot == 0 {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        };
        let id = match &self.targets[slot] {
            Some(t) => {
                self.egui
                    .update_egui_texture_from_wgpu_texture(&self.device, &view, filter, t.id);
                t.id
            }
            None => self
                .egui
                .register_native_texture(&self.device, &view, filter),
        };
        self.targets[slot] = Some(Target {
            size: [w, h],
            view,
            depth,
            id,
            drawn: None,
        });
        id
    }

    /// Settings > Advanced > Anisotropy (`[Renderer] anisotropy`, 0 for
    /// Default), as Classic bounds it: a new sampler only on a change.
    pub fn set_anisotropy(&mut self, setting: u16) {
        let a = fio_app::settings::classic_anisotropy(setting);
        let t = &mut self.textures;
        if t.anisotropy != a {
            t.anisotropy = a;
            t.sampler = TexArray::sampler(&self.device, a);
            t.bind = TexArray::bind_group(&self.device, &self.tex_layout, &t.buckets, &t.placeholder, &t.sampler);
            // The 3D view is drawn again with it.
            if let Some(t) = self.targets[0].as_mut() {
                t.drawn = None;
            }
        }
    }

    /// `--bench`: render the 3D view offscreen at `w`x`h` from each camera,
    /// waiting for the GPU after each, and return each frame's time in ms
    /// (encode, submit and GPU work). With `shot`, the last frame is read
    /// back too, to check an optimisation leaves the pixels as they were.
    pub fn bench_3d(&mut self, cams: &[Camera], w: u32, h: u32, shot: bool) -> (Vec<f64>, Option<Capture>) {
        self.view_texture(0, w, h);
        let mut times = Vec::with_capacity(cams.len());
        for (i, cam) in cams.iter().enumerate() {
            let t0 = std::time::Instant::now();
            let mut enc = self.device.create_command_encoder(&Default::default());
            // Never skipped as unchanged.
            if let Some(t) = self.targets[0].as_mut() {
                t.drawn = None;
            }
            self.draw_views(&mut enc, &[ViewJob::D3(*cam)], u64::MAX - i as u64);
            self.queue.submit([enc.finish()]);
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let capture = shot.then(|| self.read_target(0)).flatten();
        (times, capture)
    }

    /// Read view target `slot` back (RGBA8).
    fn read_target(&self, slot: usize) -> Option<Capture> {
        let t = self.targets[slot].as_ref()?;
        let [w, h] = t.size;
        let bpr = (w * 4 + 255) / 256 * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (bpr * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            t.view.texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().ok()?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            rgba.extend_from_slice(&data[y * bpr as usize..y * bpr as usize + w as usize * 4]);
        }
        Some(Capture { width: w, height: h, rgba })
    }

    /// Record the passes of the views whose content changed.
    fn draw_views(&mut self, enc: &mut wgpu::CommandEncoder, views: &[ViewJob], generation: u64) {
        self.views_drawn_last = 0;
        for job in views {
            let slot = match job {
                ViewJob::D3(_) => 0,
                ViewJob::D2 { slot, .. } => *slot,
            };
            let Some(t) = self.targets[slot].as_mut() else {
                continue;
            };
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (generation, t.size, self.lights_seen).hash(&mut h);
            let (u, clear): (Vec<f32>, wgpu::Color) = match job {
                ViewJob::D3(cam) => {
                    let aspect = t.size[0] as f32 / t.size[1] as f32;
                    let mut u = cam.view_proj(aspect, self.far).to_vec();
                    let [r, g, b] = FOG_COLOUR;
                    u.extend([cam.pos[0], cam.pos[1], cam.pos[2], if self.hide_nodraw { 1.0 } else { 0.0 }]);
                    u.extend([0.60 * VIEW_DISTANCE, 0.92 * VIEW_DISTANCE, 0.0, 1.0]);
                    u.extend([r, g, b, self.light_count as f32]);
                    u.extend([0.0, 0.0, 0.0, 0.0]);
                    u.extend(self.grid_params);
                    let clear = wgpu::Color { r: r as f64, g: g as f64, b: b as f64, a: 1.0 };
                    (u, clear)
                }
                ViewJob::D2 { u, pool, .. } => {
                    pool.hash(&mut h);
                    let s = [t.size[0] as f32, t.size[1] as f32];
                    let mut f = vec![
                        u.center[0],
                        u.center[1],
                        u.zoom,
                        u.ysign,
                        s[0],
                        s[1],
                        u.grid,
                        0.0,
                    ];
                    f.extend(u.minor);
                    f.extend(u.major);
                    f.extend(u.origin);
                    let b = u.background;
                    (
                        f,
                        wgpu::Color {
                            r: b[0] as f64,
                            g: b[1] as f64,
                            b: b[2] as f64,
                            a: 1.0,
                        },
                    )
                }
            };
            hash_f32(&mut h, &u);
            let key = h.finish();
            if t.drawn == Some(key) {
                continue;
            }
            t.drawn = Some(key);
            self.views_drawn_last += 1;

            self.queue.write_buffer(&self.ubufs[slot], 0, bytes(&u));
            if let ViewJob::D3(_) = job {
                if self.tris.len > 0 {
                    let vp: [f32; 16] = u[..16].try_into().expect("view-projection");
                    self.cull.record(&self.queue, enc, &vp);
                }
            }
            let t = self.targets[slot].as_ref().expect("target");
            let depth = t
                .depth
                .as_ref()
                .map(|d| wgpu::RenderPassDepthStencilAttachment {
                    view: d,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                });
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("view"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: depth,
                ..Default::default()
            });
            pass.set_bind_group(0, &self.binds[slot], &[]);
            match job {
                ViewJob::D3(_) => {
                    if self.tris.len > 0 {
                        pass.set_pipeline(&self.pipeline);
                        pass.set_bind_group(1, &self.textures.bind, &[]);
                        pass.set_bind_group(2, &self.light_bind, &[]);
                        pass.set_vertex_buffer(0, self.tris.buf.slice(..));
                        // The chunks the culling pass kept, in pool order.
                        pass.multi_draw_indirect(&self.cull.args, 0, self.cull.chunks());
                    }
                }
                ViewJob::D2 { pool, u, .. } => {
                    if u.grid > 0.0 {
                        pass.set_pipeline(&self.grid_pipe);
                        pass.draw(0..3, 0..1);
                    }
                    let f = &self.fills[*pool];
                    if f.len > 0 {
                        pass.set_pipeline(&self.fill_pipe);
                        pass.set_vertex_buffer(0, f.buf.slice(..));
                        pass.draw(0..f.len, 0..1);
                    }
                    for s in [&self.segs[*pool], &self.overlay[*pool]] {
                        if s.len > 0 {
                            pass.set_pipeline(&self.seg_pipe);
                            pass.set_vertex_buffer(0, s.buf.slice(..));
                            pass.draw(0..6, 0..s.len);
                        }
                    }
                }
            }
        }
    }

    /// Draw one frame: the views whose content changed into their targets,
    /// then the egui output onto the surface. With `capture`, read it back.
    pub fn frame(
        &mut self,
        views: &[ViewJob],
        generation: u64,
        jobs: &[egui::ClippedPrimitive],
        textures: egui::TexturesDelta,
        ppp: f32,
        capture: bool,
    ) -> Option<Capture> {
        self.pending.append(textures);
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                self.surface.configure(&self.device, &self.config);
                return None;
            }
        };
        let textures = std::mem::take(&mut self.pending);
        for (id, deltas) in &textures.set {
            for delta in deltas.iter() {
                self.egui
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.draw_views(&mut enc, views, generation);
        let sd = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        let user = self
            .egui
            .update_buffers(&self.device, &self.queue, &mut enc, jobs, &sd);
        let view = frame.texture.create_view(&Default::default());
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(CLASSIC_BG),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.egui.render(&mut pass.forget_lifetime(), jobs, &sd);
        }
        for id in &textures.free {
            self.egui.free_texture(id);
        }
        let mut textures = textures;
        textures.clear();
        let mut out = None;
        let (w, h) = (self.config.width, self.config.height);
        let bpr = (w * 4 + 255) / 256 * 256;
        let readback = capture.then(|| {
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (bpr * h) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            enc.copy_texture_to_buffer(
                frame.texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bpr),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            buf
        });
        self.queue.submit(user.into_iter().chain([enc.finish()]));
        if let Some(buf) = readback {
            let slice = buf.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            let data = slice.get_mapped_range().expect("map");
            let bgra = matches!(
                self.config.format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            );
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                let row = &data[y * bpr as usize..y * bpr as usize + w as usize * 4];
                for px in row.chunks_exact(4) {
                    if bgra {
                        rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                    } else {
                        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                    }
                }
            }
            out = Some(Capture {
                width: w,
                height: h,
                rgba,
            });
        }
        self.queue.present(frame);
        out
    }
}
