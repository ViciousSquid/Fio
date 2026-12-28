//! The reflection probes (`_update_reflection_probes`,
//! `_capture_reflection_probe`): for each ReflectionProbe the world around
//! it, taken once when it is first seen, moved or resized, when a map comes
//! or Play starts, and kept as an equirectangular picture. The water near
//! one reflects it instead of the sky (passes/water.rs), and Advanced's
//! reflections fall back on the nearest one's (`HdEnv::set_probe`).
//!
//! A picture is Classic's, as Play draws it, of what stands still: the
//! passes choose by [`View::probe`](crate::passes::View). It is mirrored
//! about the horizon (`probe_equirect.frag`), so the view straight down is
//! never taken. It waits for the textures and models still loading, so that
//! it holds no stand-ins (Python loads those before its first frame).

use fio_app::drawn::{Begin as _, Draw as _};
use fio_app::water_joins::Probe;

/// `PROBE_FACE_SIZE`, until `Knob::ProbeSize` says otherwise.
pub const FACE: u32 = 128;

/// Which way each face looks, and its up: the two sides, straight up, back
/// and front.
pub const FACES: [[[f32; 3]; 2]; 5] = [
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
    [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
];

/// One probe and its picture.
pub struct Held {
    pub probe: Probe,
    pub view: wgpu::TextureView,
    /// Whether the picture has been drawn.
    pub taken: bool,
}

/// The probes' pictures. (No probe: nothing made.)
pub struct Probes {
    pub held: Vec<Held>,
    /// Moves when a probe or its picture does.
    pub version: u64,
    /// Whether the world can be drawn as it is meant to look.
    pub ready: bool,
    /// Whether anything shows them: they are taken only then.
    pub wanted: bool,
    seen: Option<(bool, u64)>,
    gpu: Option<Pipes>,
    /// [`Probes::face_size`].
    face: u32,
}

impl Default for Probes {
    fn default() -> Probes {
        Probes {
            held: Vec::new(),
            version: 0,
            ready: false,
            wanted: false,
            seen: None,
            gpu: None,
            face: FACE,
        }
    }
}

struct Pipes {
    pipe: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    samp: wgpu::Sampler,
    faces: wgpu::Texture,
}

/// Python's key: hundredths of a unit.
fn same(a: &Probe, b: &Probe) -> bool {
    let near = |x: f64, y: f64| (x * 100.0).round() == (y * 100.0).round();
    (0..3).all(|k| near(a.pos[k], b.pos[k])) && near(a.radius, b.radius)
}

impl Probes {
    /// How wide each of a picture's views is, in pixels.
    pub fn face_size(&self) -> u32 {
        self.face
    }

    /// `Knob::ProbeSize`: the pictures are taken again at another size.
    pub fn set_face_size(&mut self, face: u32) {
        if self.face != face {
            self.face = face;
            self.gpu = None;
            self.version += u64::from(!self.held.is_empty());
            self.held.clear();
        }
    }

    /// The map's probes now; all taken again when `playing` or the map's
    /// `epoch` changed.
    pub fn sync(&mut self, d: &wgpu::Device, probes: &[Probe], playing: bool, epoch: u64) {
        if self.seen != Some((playing, epoch)) {
            self.seen = Some((playing, epoch));
            if !self.held.is_empty() {
                self.version += 1;
            }
            self.held.iter_mut().for_each(|h| h.taken = false);
        }
        if self.held.len() == probes.len()
            && self.held.iter().zip(probes).all(|(h, p)| same(&h.probe, p))
        {
            return;
        }
        let mut old = std::mem::take(&mut self.held);
        for p in probes {
            let kept = old
                .iter()
                .position(|h| same(&h.probe, p))
                .map(|i| old.swap_remove(i));
            self.held.push(kept.unwrap_or_else(|| {
                let t = d.create_texture(&wgpu::TextureDescriptor {
                    label: Some("reflection probe"),
                    size: wgpu::Extent3d {
                        width: 4 * self.face,
                        height: 2 * self.face,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                Held {
                    probe: *p,
                    view: t.create_view(&Default::default()),
                    taken: false,
                }
            }));
        }
        self.version += 1;
    }

    /// The probe to take a picture from next, if it can be taken now.
    pub fn next(&self) -> Option<usize> {
        self.held
            .iter()
            .position(|h| !h.taken)
            .filter(|_| self.ready && self.wanted)
    }

    /// Whether a picture is still to be taken.
    pub fn waiting(&self) -> bool {
        self.wanted && self.held.iter().any(|h| !h.taken)
    }

    /// Advanced's: the one nearest `eye`, once it has its picture.
    pub fn nearest(&self, eye: [f32; 3]) -> Option<&Held> {
        let d2 = |h: &Held| {
            (0..3)
                .map(|k| (h.probe.pos[k] - f64::from(eye[k])).powi(2))
                .sum::<f64>()
        };
        self.held
            .iter()
            .min_by(|a, b| d2(a).total_cmp(&d2(b)))
            .filter(|h| h.taken)
    }

    /// Face `k`, just drawn into `from`, kept for [`Probes::finish`].
    pub fn face(
        &mut self,
        d: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        k: usize,
        from: &wgpu::Texture,
    ) {
        let gpu = self
            .gpu
            .get_or_insert_with(|| Pipes::new(d, from.format(), self.face));
        let to = wgpu::TexelCopyTextureInfo {
            texture: &gpu.faces,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: k as u32,
            },
            aspect: wgpu::TextureAspect::All,
        };
        enc.copy_texture_to_texture(
            from.as_image_copy(),
            to,
            wgpu::Extent3d {
                width: self.face,
                height: self.face,
                depth_or_array_layers: 1,
            },
        );
    }

    /// The faces drawn out as probe `i`'s picture (`_probe_cube_to_equirect`).
    pub fn finish(&mut self, d: &wgpu::Device, enc: &mut wgpu::CommandEncoder, i: usize) {
        let Some(gpu) = &self.gpu else { return };
        let held = &mut self.held[i];
        held.taken = true;
        self.version += 1;
        let faces = gpu.faces.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("reflection probe"),
            layout: &gpu.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&faces),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&gpu.samp),
                },
            ],
        });
        let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
            label: Some("reflection probe"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &held.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&gpu.pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw_list(0..3, 0..1);
    }
}

impl Pipes {
    fn new(d: &wgpu::Device, format: wgpu::TextureFormat, face: u32) -> Pipes {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reflection probe"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reflection probe"),
            source: wgpu::ShaderSource::Wgsl(EQUIRECT.into()),
        });
        let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("reflection probe"),
            layout: Some(&d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("reflection probe"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            })),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("probe_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("probe_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let samp = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("reflection probe"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let faces = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("reflection probe faces"),
            size: wgpu::Extent3d {
                width: face,
                height: face,
                depth_or_array_layers: FACES.len() as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Pipes {
            pipe,
            layout,
            samp,
            faces,
        }
    }
}

/// `probe_equirect.frag`, with the cube's faces as [`FACES`] drew them: each
/// texel's direction (never below the horizon: a reflection a wave tips
/// below it finds the walls just above, not the floor) on the face it falls
/// on, across `f x up` and up.
const EQUIRECT: &str = r#"
@group(0) @binding(0) var faces: texture_2d_array<f32>;
@group(0) @binding(1) var samp: sampler;
struct PO { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn probe_vs(@builtin(vertex_index) i: u32) -> PO {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return PO(vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0), p);
}
@fragment fn probe_fs(i: PO) -> @location(0) vec4<f32> {
    let yaw = (i.uv.x - 0.5) * 6.28318531;
    let pitch = (0.5 - i.uv.y) * 3.14159265;
    let across = cos(pitch);
    let d = vec3<f32>(across * sin(yaw), abs(sin(pitch)), -across * cos(yaw));
    let a = abs(d);
    var layer: i32;
    var st: vec2<f32>;
    if (a.y >= a.x && a.y >= a.z) {
        layer = 2;
        st = vec2<f32>(d.x, d.z) / a.y;
    } else if (a.x >= a.z) {
        layer = select(1, 0, d.x > 0.0);
        st = vec2<f32>(sign(d.x) * d.z, d.y) / a.x;
    } else {
        layer = select(4, 3, d.z > 0.0);
        st = vec2<f32>(-sign(d.z) * d.x, d.y) / a.z;
    }
    return vec4<f32>(textureSampleLevel(faces, samp, vec2<f32>(0.5 + 0.5 * st.x, 0.5 - 0.5 * st.y), layer, 0.0).rgb, 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// Every face's across is the one the shader reads it by.
    #[test]
    fn the_shader_reads_the_faces_as_drawn() {
        let cross = |a: [f32; 3], b: [f32; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let across = [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
        ];
        for ([f, up], want) in FACES.into_iter().zip(across) {
            assert_eq!(cross(f, up), want);
        }
    }

    #[test]
    fn a_probe_is_the_same_within_a_hundredth() {
        let p = |x: f64, radius: f64| Probe {
            pos: [x, 0.0, 0.0],
            radius,
        };
        assert!(same(&p(1.0, 512.0), &p(1.001, 512.0)));
        assert!(!same(&p(1.0, 512.0), &p(1.02, 512.0)));
        assert!(!same(&p(1.0, 512.0), &p(1.0, 500.0)));
    }
}
