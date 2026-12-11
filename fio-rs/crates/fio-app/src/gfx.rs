use crate::mapview::Mesh;
use std::sync::Arc;
use winit::window::Window;

/// Classic dark background (placeholder: no Classic palette exists in Rust yet).
pub const CLASSIC_BG: wgpu::Color = wgpu::Color { r: 0.08, g: 0.09, b: 0.11, a: 1.0 };
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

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
    /// Column-major view-projection (right-handed, Y up, depth 0..1).
    fn view_proj(&self, aspect: f32, far: f32) -> [f32; 16] {
        let f = self.forward();
        let norm = |v: [f32; 3]| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
            [v[0] / l, v[1] / l, v[2] / l]
        };
        let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let s = norm(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(s, f);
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

pub struct Gfx {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    n_indices: u32,
    far: f32,
}

fn make_depth(device: &wgpu::Device, w: u32, h: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

impl Gfx {
    pub fn new(window: Arc<Window>, mesh: &Mesh) -> Self {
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
                targets: &[Some(config.format.into())],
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
        let flat: Vec<f32> = mesh.vertices.iter().flatten().copied().collect();
        let mk = |data: Vec<u8>, usage| {
            // Never create a zero-sized buffer.
            let mut data = data;
            if data.is_empty() {
                data = vec![0; 4];
            }
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: data.len() as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&b, 0, &data);
            b
        };
        let vbuf = mk(bytes(&flat), wgpu::BufferUsages::VERTEX);
        let ibuf = mk(mesh.indices.iter().flat_map(|v| v.to_ne_bytes()).collect(), wgpu::BufferUsages::INDEX);
        let ext = (0..3).map(|k| (mesh.bounds.1[k] - mesh.bounds.0[k]).abs()).fold(1.0, f64::max);
        let depth = make_depth(&device, config.width, config.height);
        Self {
            surface,
            device,
            queue,
            config,
            depth,
            pipeline,
            ubuf,
            bind,
            vbuf,
            ibuf,
            n_indices: mesh.indices.len() as u32,
            far: (ext * 4.0).max(1000.0) as f32,
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        self.depth = make_depth(&self.device, w, h);
    }

    /// Render one frame; if `readback`, return (unique colours, non-background fraction).
    pub fn render(&mut self, cam: &Camera, readback: bool) -> Option<(usize, f32)> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                self.surface.configure(&self.device, &self.config);
                return None;
            }
        };
        let aspect = self.config.width as f32 / self.config.height as f32;
        let mut u = cam.view_proj(aspect, self.far).to_vec();
        u.extend([0.4, 0.8, 0.3, 0.0]);
        self.queue.write_buffer(&self.ubuf, 0, &bytes(&u));
        let view = frame.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("map"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(CLASSIC_BG), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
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
        let mut out = None;
        if readback {
            let (w, h) = (self.config.width, self.config.height);
            let bpr = (w * 4 + 255) / 256 * 256;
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
            self.queue.submit([enc.finish()]);
            let slice = buf.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            let data = slice.get_mapped_range().expect("map");
            let mut set = std::collections::HashSet::new();
            let first = [data[0], data[1], data[2]];
            let (mut diff, mut total) = (0usize, 0usize);
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let o = y * bpr as usize + x * 4;
                    let px = [data[o], data[o + 1], data[o + 2]];
                    set.insert(px);
                    total += 1;
                    if px != first {
                        diff += 1;
                    }
                }
            }
            // Pixel (0,0) is background unless geometry fills the corner.
            out = Some((set.len(), diff as f32 / total as f32));
        } else {
            self.queue.submit([enc.finish()]);
        }
        self.queue.present(frame);
        out
    }
}
