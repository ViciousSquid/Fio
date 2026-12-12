use crate::mapview::{Mesh, MeshVertex};
use fio_render::TransformTable;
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

const SHADER: &str = r#"
struct U { vp: mat4x4<f32>, light: vec4<f32> };
struct BrushTransform { centre: vec4<f32>, axis_angle: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> transforms: array<BrushTransform>;

fn rotate_axis_angle(v: vec3<f32>, axis_angle: vec4<f32>) -> vec3<f32> {
    let angle = radians(axis_angle.w);
    if abs(angle) < 0.000001 {
        return v;
    }
    let axis_len = length(axis_angle.xyz);
    if axis_len < 0.000001 {
        return v;
    }
    let axis = axis_angle.xyz / axis_len;
    let c = cos(angle);
    let s = sin(angle);
    return v * c + cross(axis, v) * s + axis * dot(axis, v) * (1.0 - c);
}

struct VO {
    @builtin(position) pos: vec4<f32>,
    @location(0) n: vec3<f32>,
    @location(1) c: vec3<f32>
};

@vertex fn vs(
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) c: vec3<f32>,
    @location(3) slot: u32
) -> VO {
    let transform = transforms[slot];
    let world_pos = transform.centre.xyz + rotate_axis_angle(p, transform.axis_angle);
    var o: VO;
    o.pos = u.vp * vec4<f32>(world_pos, 1.0);
    o.n = rotate_axis_angle(n, transform.axis_angle);
    o.c = c;
    return o;
}

@fragment fn fs(i: VO) -> @location(0) vec4<f32> {
    let d = max(dot(normalize(i.n), normalize(u.light.xyz)), 0.0);
    return vec4<f32>(i.c * (0.3 + 0.7 * d), 1.0);
}
"#;

fn bytes(f: &[f32]) -> Vec<u8> {
    f.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn vertex_bytes(vertices: &[MeshVertex]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vertices.len() * 40);
    for vertex in vertices {
        for value in vertex
            .position
            .iter()
            .chain(vertex.normal.iter())
            .chain(vertex.colour.iter())
        {
            out.extend_from_slice(&value.to_ne_bytes());
        }
        out.extend_from_slice(&vertex.transform_slot.to_ne_bytes());
    }
    out
}

fn index_bytes(indices: &[u32]) -> Vec<u8> {
    indices.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

/// WGSL storage layout: two vec4<f32> fields (32 bytes, 16-byte aligned).
fn transform_bytes(table: &TransformTable) -> Vec<u8> {
    let rows = table.rows();
    let mut out = Vec::with_capacity(rows.max(1) * 32);
    for row in 0..rows.max(1) {
        if row < rows {
            let b = row * 6;
            for axis in 0..3 {
                out.extend_from_slice(&(table.bounds[b + axis] as f32).to_ne_bytes());
            }
            out.extend_from_slice(&0.0f32.to_ne_bytes());
            let r = row * 4;
            for axis in 0..4 {
                out.extend_from_slice(&table.rot[r + axis].to_ne_bytes());
            }
        } else {
            for _ in 0..8 {
                out.extend_from_slice(&0.0f32.to_ne_bytes());
            }
        }
    }
    out
}

fn make_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    data: Vec<u8>,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let data = if data.is_empty() { vec![0; 4] } else { data };
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: data.len() as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, &data);
    buffer
}

fn make_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    ubuf: &wgpu::Buffer,
    tbuf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("frame transforms"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: tbuf.as_entire_binding(),
            },
        ],
    })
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
        let (sy, cy, sp, cp) = (
            self.yaw.sin(),
            self.yaw.cos(),
            self.pitch.sin(),
            self.pitch.cos(),
        );
        [cy * cp, sp, sy * cp]
    }
    /// Column-major view-projection (right-handed, Y up, depth 0..1).
    fn view_proj(&self, aspect: f32, far: f32) -> [f32; 16] {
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
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let s = norm(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(s, f);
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

pub struct Gfx {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    ubuf: wgpu::Buffer,
    transform_layout: wgpu::BindGroupLayout,
    transform_buffer: wgpu::Buffer,
    transform_version: u64,
    transform_generation: u64,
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
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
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
    pub fn new(window: Arc<Window>, mesh: &Mesh, transforms: &TransformTable) -> Self {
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
            label: Some("map uniforms and brush transforms"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let transform_buffer = make_buffer(
            &device,
            &queue,
            transform_bytes(transforms),
            wgpu::BufferUsages::STORAGE,
        );
        let bind = make_bind_group(&device, &bgl, &ubuf, &transform_buffer);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x3,
            3 => Uint32
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("map"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 40,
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
        let vbuf = make_buffer(
            &device,
            &queue,
            vertex_bytes(&mesh.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let ibuf = make_buffer(
            &device,
            &queue,
            index_bytes(&mesh.indices),
            wgpu::BufferUsages::INDEX,
        );
        let ext = (0..3)
            .map(|k| (mesh.bounds.1[k] - mesh.bounds.0[k]).abs())
            .fold(1.0, f64::max);
        let depth = make_depth(&device, config.width, config.height);
        Self {
            surface,
            device,
            queue,
            config,
            depth,
            pipeline,
            ubuf,
            transform_layout: bgl,
            transform_buffer,
            transform_version: transforms.transform_version(),
            transform_generation: transforms.generation,
            bind,
            vbuf,
            ibuf,
            n_indices: mesh.indices.len() as u32,
            far: (ext * 4.0).max(1000.0) as f32,
        }
    }

    /// Replace static brush geometry after the world's structural epoch changes.
    pub fn replace_mesh(&mut self, mesh: &Mesh) {
        self.vbuf = make_buffer(
            &self.device,
            &self.queue,
            vertex_bytes(&mesh.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        self.ibuf = make_buffer(
            &self.device,
            &self.queue,
            index_bytes(&mesh.indices),
            wgpu::BufferUsages::INDEX,
        );
        self.n_indices = mesh.indices.len() as u32;
        let ext = (0..3)
            .map(|k| (mesh.bounds.1[k] - mesh.bounds.0[k]).abs())
            .fold(1.0, f64::max);
        self.far = (ext * 4.0).max(1000.0) as f32;
    }

    fn sync_transforms(&mut self, table: &TransformTable) {
        let version = table.transform_version();
        if self.transform_generation == table.generation && self.transform_version == version {
            return;
        }
        let data = transform_bytes(table);
        if data.len() as u64 > self.transform_buffer.size() {
            self.transform_buffer =
                make_buffer(&self.device, &self.queue, data, wgpu::BufferUsages::STORAGE);
            self.bind = make_bind_group(
                &self.device,
                &self.transform_layout,
                &self.ubuf,
                &self.transform_buffer,
            );
        } else {
            self.queue.write_buffer(&self.transform_buffer, 0, &data);
        }
        self.transform_generation = table.generation;
        self.transform_version = version;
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
    pub fn render(
        &mut self,
        cam: &Camera,
        transforms: &TransformTable,
        readback: bool,
    ) -> Option<(usize, f32)> {
        self.sync_transforms(transforms);
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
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
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(CLASSIC_BG),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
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


#[cfg(test)]
mod tests {
    use super::*;
    use fio_world::Handle;

    #[test]
    fn storage_buffer_matches_the_python_transform_column_layout() {
        let handle = Handle { slot: 4, gen: 2 };
        let mut table = TransformTable::from_rows([(handle, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0])]);
        assert!(table.write_transform(handle, [12.0, 20.0, 30.0], Some([0.0, 1.0, 0.0, 90.0])));
        let raw = transform_bytes(&table);
        let values: Vec<f32> = raw
            .chunks_exact(4)
            .map(|chunk| f32::from_ne_bytes(chunk.try_into().unwrap()))
            .collect();
        assert_eq!(values, [12.0, 20.0, 30.0, 0.0, 0.0, 1.0, 0.0, 90.0]);
    }

    #[test]
    fn vertex_upload_keeps_the_dense_slot_after_three_vec3_attributes() {
        let vertex = MeshVertex {
            position: [1.0, 2.0, 3.0],
            normal: [0.0, 1.0, 0.0],
            colour: [0.25, 0.5, 0.75],
            transform_slot: 0x12345678,
        };
        let raw = vertex_bytes(&[vertex]);
        assert_eq!(raw.len(), 40);
        assert_eq!(&raw[36..40], &0x12345678u32.to_ne_bytes());
    }
}
