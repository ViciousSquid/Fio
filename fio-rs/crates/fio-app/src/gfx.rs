//! wgpu renderer: the 3D view into an offscreen target (shown as an egui
//! image in the editor layout), then the egui UI onto the window surface.

use fio_app::mapview::Mesh;
use std::sync::Arc;
use winit::window::Window;

/// Classic dark background (placeholder: no Classic palette exists in Rust yet).
pub const CLASSIC_BG: wgpu::Color = wgpu::Color { r: 0.08, g: 0.09, b: 0.11, a: 1.0 };
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// egui samples user textures as Rgba8Unorm.
const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

const SHADER: &str = r#"
struct U { vp: mat4x4<f32>, light: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
struct VO { @builtin(position) pos: vec4<f32>, @location(0) n: vec3<f32>, @location(1) c: vec3<f32> };
@vertex fn vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec3<f32>) -> VO {
    var o: VO; o.pos = u.vp * vec4<f32>(p, 1.0); o.n = n; o.c = c; return o;
}
@fragment fn fs(i: VO) -> @location(0) vec4<f32> {
    let d = max(dot(normalize(i.n), normalize(u.light.xyz)), 0.0);
    return vec4<f32>(i.c * (0.3 + 0.7 * d), 1.0);
}
"#;

fn bytes(f: &[f32]) -> Vec<u8> {
    f.iter().flat_map(|v| v.to_ne_bytes()).collect()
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
        let (sy, cy, sp, cp) = (self.yaw.sin(), self.yaw.cos(), self.pitch.sin(), self.pitch.cos());
        [cy * cp, sp, sy * cp]
    }
    /// Right and up unit vectors of the view.
    pub fn basis(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let f = self.forward();
        let norm = |v: [f32; 3]| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
            [v[0] / l, v[1] / l, v[2] / l]
        };
        let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let s = norm(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(s, f);
        (f, s, u)
    }
    /// World-space ray direction through normalised device coords (-1..1, y up).
    pub fn ray(&self, ndc: [f32; 2], aspect: f32) -> [f32; 3] {
        let (f, s, u) = self.basis();
        let t = (self.fov_y.to_radians() / 2.0).tan();
        let (a, b) = (ndc[0] * t * aspect, ndc[1] * t);
        [f[0] + s[0] * a + u[0] * b, f[1] + s[1] * a + u[1] * b, f[2] + s[2] * a + u[2] * b]
    }
    /// Column-major view-projection (right-handed, Y up, depth 0..1).
    fn view_proj(&self, aspect: f32, far: f32) -> [f32; 16] {
        let (f, s, u) = self.basis();
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let e = self.pos;
        let view = [
            s[0], u[0], -f[0], 0.0, s[1], u[1], -f[1], 0.0, s[2], u[2], -f[2], 0.0, -dot(s, e), -dot(u, e), dot(f, e), 1.0,
        ];
        let (near, t) = (self.near, (self.fov_y.to_radians() / 2.0).tan());
        let proj = [
            1.0 / (t * aspect), 0.0, 0.0, 0.0, 0.0, 1.0 / t, 0.0, 0.0, 0.0, 0.0, far / (near - far), -1.0, 0.0, 0.0,
            near * far / (near - far), 0.0,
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

struct SceneTarget {
    size: [u32; 2],
    view: wgpu::TextureView,
    depth: wgpu::TextureView,
    id: egui::TextureId,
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

pub struct Gfx {
    surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pub egui: egui_wgpu::Renderer,
    pipeline: wgpu::RenderPipeline,
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    n_indices: u32,
    scene: Option<SceneTarget>,
    /// egui texture updates not yet applied (kept across a lost frame).
    pending: egui::TexturesDelta,
    pub far: f32,
}

fn make_tex(device: &wgpu::Device, w: u32, h: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size.max(4),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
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
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");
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

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("map"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("u"),
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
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
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("map"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 36,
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
            primitive: wgpu::PrimitiveState::default(), // no culling: robust to winding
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
        let egui = egui_wgpu::Renderer::new(&device, config.format, egui_wgpu::RendererOptions::default());
        let vbuf = buffer(&device, 4, wgpu::BufferUsages::VERTEX);
        let ibuf = buffer(&device, 4, wgpu::BufferUsages::INDEX);
        Self { surface, device, queue, config, egui, pipeline, ubuf, bind, vbuf, ibuf, n_indices: 0, scene: None, pending: Default::default(), far: 10000.0 }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
    }

    /// Upload the assembled scene mesh; buffers grow geometrically, so most
    /// edits are a `write_buffer` into the existing allocation.
    pub fn upload(&mut self, mesh: &Mesh) {
        let v: Vec<f32> = mesh.vertices.iter().flatten().copied().collect();
        let vb = bytes(&v);
        let ib: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
        if (vb.len() as u64) > self.vbuf.size() {
            self.vbuf = buffer(&self.device, (vb.len() as u64).next_power_of_two(), wgpu::BufferUsages::VERTEX);
        }
        if (ib.len() as u64) > self.ibuf.size() {
            self.ibuf = buffer(&self.device, (ib.len() as u64).next_power_of_two(), wgpu::BufferUsages::INDEX);
        }
        if !vb.is_empty() {
            self.queue.write_buffer(&self.vbuf, 0, &vb);
        }
        if !ib.is_empty() {
            self.queue.write_buffer(&self.ibuf, 0, &ib);
        }
        self.n_indices = mesh.indices.len() as u32;
        let ext = (0..3).map(|k| (mesh.bounds.1[k] - mesh.bounds.0[k]).abs()).filter(|e| e.is_finite()).fold(1.0, f64::max);
        self.far = (ext * 4.0).max(10000.0) as f32;
    }

    /// The egui texture the 3D view renders into, sized `w`x`h` pixels.
    pub fn scene_texture(&mut self, w: u32, h: u32) -> egui::TextureId {
        let (w, h) = (w.max(1), h.max(1));
        if let Some(s) = &self.scene {
            if s.size == [w, h] {
                return s.id;
            }
        }
        let view = make_tex(
            &self.device,
            w,
            h,
            SCENE_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = make_tex(&self.device, w, h, DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let id = match &self.scene {
            Some(s) => {
                self.egui.update_egui_texture_from_wgpu_texture(&self.device, &view, wgpu::FilterMode::Linear, s.id);
                s.id
            }
            None => self.egui.register_native_texture(&self.device, &view, wgpu::FilterMode::Linear),
        };
        self.scene = Some(SceneTarget { size: [w, h], view, depth, id });
        id
    }

    /// Draw one frame: the 3D view (if `cam`) into the scene target, then the
    /// egui output onto the surface. With `capture`, read the frame back.
    pub fn frame(
        &mut self,
        cam: Option<&Camera>,
        jobs: &[egui::ClippedPrimitive],
        textures: egui::TexturesDelta,
        ppp: f32,
        capture: bool,
    ) -> Option<Capture> {
        self.pending.append(textures);
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                self.surface.configure(&self.device, &self.config);
                return None;
            }
        };
        let textures = std::mem::take(&mut self.pending);
        for (id, deltas) in &textures.set {
            for delta in deltas.iter() {
                self.egui.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        if let (Some(cam), Some(scene)) = (cam, &self.scene) {
            let aspect = scene.size[0] as f32 / scene.size[1] as f32;
            let mut u = cam.view_proj(aspect, self.far).to_vec();
            u.extend([0.4, 0.8, 0.3, 0.0]);
            self.queue.write_buffer(&self.ubuf, 0, &bytes(&u));
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(CLASSIC_BG), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &scene.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if self.n_indices > 0 {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind, &[]);
                pass.set_vertex_buffer(0, self.vbuf.slice(..));
                pass.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.n_indices, 0, 0..1);
            }
        }
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point: ppp };
        let user = self.egui.update_buffers(&self.device, &self.queue, &mut enc, jobs, &sd);
        let view = frame.texture.create_view(&Default::default());
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(CLASSIC_BG), store: wgpu::StoreOp::Store },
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
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) },
                },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            buf
        });
        self.queue.submit(user.into_iter().chain([enc.finish()]));
        if let Some(buf) = readback {
            let slice = buf.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            let data = slice.get_mapped_range().expect("map");
            let bgra = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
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
            out = Some(Capture { width: w, height: h, rgba });
        }
        self.queue.present(frame);
        out
    }
}
