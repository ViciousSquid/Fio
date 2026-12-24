//! The mirrors' pass: each mirror's picture (`fio_app::mirror_views`), drawn
//! by the renderer into a target of its own, laid over its faces at the end
//! of the opaque stage, as the portal views are (`portal_gfx.rs`).
//!
//! The picture is the frame's size and was drawn with the frame's projection,
//! left for right, so a pixel of the glass is the picture's pixel in the same
//! row, counted from the other side. Over the last quarter of its
//! Fade Distance (the cull distance, or a lower one of its own) it fades to the plain glass the world pass drew under it.

use crate::multisample::Sampled;
use fio_app::drawn::Draw as _;
use fio_app::mirror_views::{Mirror, Node, MAX_MIRRORS};

pub const MIRROR_WGSL: &str = r#"
// ---- mirrors (mirror_views.rs) ----
@group(3) @binding(0) var mirror_view: texture_2d<f32>;
struct MO { @builtin(position) pos: vec4<f32>, @location(0) world: vec3<f32>, @location(1) @interpolate(flat) own: f32 };
// w: the face's own Fade Distance (0: the cull distance).
@vertex fn mirror_vs(@location(0) p: vec4<f32>) -> MO {
    var o: MO;
    o.pos = clip_of(p.xyz);
    o.world = p.xyz;
    o.own = p.w;
    return o;
}
@fragment fn mirror_fs(i: MO) -> @location(0) vec4<f32> {
    let at = vec2<i32>(i.pos.xy);
    let wide = i32(textureDimensions(mirror_view).x);
    let c = textureLoad(mirror_view, vec2<i32>(wide - 1 - at.x, at.y), 0).rgb;
    let far = select(u.right.w, min(i.own, u.right.w), i.own > 0.0);
    let a = 1.0 - smoothstep(0.75 * far, far, distance(i.world, u.cam.xyz));
    // A mirror gives back a little less than it gets, green the most.
    return vec4<f32>(c * vec3<f32>(0.93, 0.95, 0.94) * a, a);
}
"#;

/// One mirror drawn this frame.
struct Drawn {
    vertices: std::ops::Range<u32>,
    bind: wgpu::BindGroup,
}

pub struct MirrorPass {
    layout: wgpu::BindGroupLayout,
    /// Classic, Advanced.
    pipe: [Sampled; 2],
    vbuf: wgpu::Buffer,
    /// Each node's vertices in `vbuf`.
    ranges: Vec<std::ops::Range<u32>>,
    drawn: Vec<Drawn>,
}

fn vertex_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mirrors"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl MirrorPass {
    /// `module` is the 3D prelude with [`MIRROR_WGSL`]; `groups` the 3D
    /// view's groups 0..2; `clamp` whether the device draws depth-clamped.
    pub fn new(
        device: &crate::later::Device,
        module: &crate::later::ShaderModule,
        groups: [&wgpu::BindGroupLayout; 3],
        formats: [wgpu::TextureFormat; 2],
        depth_format: wgpu::TextureFormat,
        clamp: bool,
        subgroups: bool,
    ) -> MirrorPass {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mirror"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mirror"),
            bind_group_layouts: &[
                Some(groups[0]),
                Some(groups[1]),
                Some(groups[2]),
                Some(&layout),
            ],
            immediate_size: 0,
        });
        // Premultiplied, over the glass. Alpha goes to 1: Advanced reflects
        // nothing more onto it.
        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let pipe = formats.map(|format| {
            let again =
                crate::passes::again(device, subgroups, "mirrors", || MIRROR_WGSL.to_string());
            Sampled::new(
                device,
                again,
                &crate::later::RenderPipelineDescriptor {
                    label: Some("mirror"),
                    layout: Some(&pl),
                    vertex: crate::later::VertexState {
                        module,
                        entry_point: Some("mirror_vs"),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: 16,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &wgpu::vertex_attr_array![0 => Float32x4],
                        })],
                    },
                    fragment: Some(crate::later::FragmentState {
                        module,
                        entry_point: Some("mirror_fs"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState {
                                color: over,
                                alpha: over,
                            }),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        unclipped_depth: clamp,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: depth_format,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        // Over the glass it lies on.
                        bias: wgpu::DepthBiasState {
                            constant: -4,
                            slope_scale: -1.0,
                            clamp: 0.0,
                        },
                    }),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                },
            )
        });
        MirrorPass {
            layout,
            pipe,
            vbuf: vertex_buffer(device, 1024),
            ranges: Vec::new(),
            drawn: Vec::with_capacity(MAX_MIRRORS),
        }
    }

    /// The faces of the mirrors the view may show, when they changed.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        near: &[Mirror],
        nodes: &[Node],
    ) {
        self.ranges.clear();
        let mut points: Vec<[f32; 4]> = Vec::new();
        for n in nodes {
            let from = points.len() as u32;
            // In a reflection the fade ends sooner than a face's own.
            let within = n.parent.is_some();
            points.extend(near[n.mirror].tris.iter().map(|&[x, y, z, own]| {
                let end = n.fade as f32;
                let own = match own {
                    _ if !within => own,
                    v if v > 0.0 => v.min(end),
                    _ => end,
                };
                [x, y, z, own]
            }));
            self.ranges.push(from..points.len() as u32);
        }
        let data: &[u8] = bytemuck::cast_slice(&points);
        if data.len() as u64 > self.vbuf.size() {
            self.vbuf = vertex_buffer(device, (data.len() as u64).next_power_of_two());
        }
        if !data.is_empty() {
            queue.write_buffer(&self.vbuf, 0, data);
        }
    }

    /// The mirrors of the next view drawn: each one's node and its picture.
    pub fn prepare<'a>(
        &mut self,
        device: &wgpu::Device,
        views: impl Iterator<Item = (usize, &'a wgpu::TextureView)>,
    ) {
        self.drawn.clear();
        for (i, picture) in views {
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mirror"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(picture),
                }],
            });
            self.drawn.push(Drawn {
                vertices: self.ranges[i].clone(),
                bind,
            });
        }
    }

    pub fn free_samples(&mut self) {
        self.pipe.iter_mut().for_each(Sampled::free);
    }

    pub fn clear(&mut self) {
        self.drawn.clear();
    }

    /// The mirrors, at the end of the opaque stage (groups 0..2 bound).
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, hd: bool, samples: u32) {
        if self.drawn.is_empty() {
            return;
        }
        pass.set_pipeline(self.pipe[usize::from(hd)].at(samples));
        pass.set_vertex_buffer(0, self.vbuf.slice(..));
        for d in &self.drawn {
            pass.set_bind_group(3, &d.bind, &[]);
            pass.draw_list(d.vertices.clone(), 0..1);
        }
    }
}
