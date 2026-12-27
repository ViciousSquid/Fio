//! The grey start (Rust only): Fio opens in greys with Play alone in colour
//! (and any dialog opened meanwhile),
//! and the colour comes in by itself. The whole interface is drawn as ever,
//! into a picture, and one pass puts that on the window in greys; nothing is
//! made for it, or drawn, once the colour is in.

use crate::drawn::{Begin as _, Draw as _};
use std::time::{Duration, Instant};

/// How long it stays grey, and how long the colour takes to come in.
pub const WAIT: Duration = Duration::from_millis(700);
pub const FADE: Duration = Duration::from_millis(1100);

/// How much grey is left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum GreyStart {
    /// Not in this run, or no longer.
    #[default]
    Over,
    /// From the first frame on.
    Asked,
    /// The colour starts to come in at this time.
    Until(Instant),
}

impl GreyStart {
    /// The grey at `now`, 1 to 0. The first call starts the clock.
    pub fn amount(&mut self, now: Instant) -> f32 {
        if *self == GreyStart::Asked {
            *self = GreyStart::Until(now + WAIT);
        }
        let GreyStart::Until(at) = *self else {
            return 0.0;
        };
        let t = now.saturating_duration_since(at).as_secs_f32() / FADE.as_secs_f32();
        if t >= 1.0 {
            *self = GreyStart::Over;
            return 0.0;
        }
        1.0 - t * t * (3.0 - 2.0 * t)
    }

    /// When the next frame is wanted: the fade's start, then every one.
    pub fn next(&self, now: Instant) -> Option<Duration> {
        match self {
            GreyStart::Until(at) => Some(at.saturating_duration_since(now)),
            GreyStart::Asked => Some(Duration::ZERO),
            GreyStart::Over => None,
        }
    }

    /// A map is opened: the colour starts coming in now, if it has not yet.
    pub fn hurry(&mut self, now: Instant) {
        if let GreyStart::Until(at) = self {
            *at = (*at).min(now);
        }
    }
}

/// What the renderer needs of it for a frame.
#[derive(Clone, Copy, Debug)]
pub struct Grey {
    pub amount: f32,
    /// What keeps its colour: left, top, right, bottom in pixels (0, 0, 0, 0:
    /// nothing).
    pub keep: [[f32; 4]; KEPT],
}

/// Play, and as many dialogs over one another.
pub const KEPT: usize = 8;

const SHADER: &str = r#"
struct Grey { amount: vec4<f32>, keep: array<vec4<f32>, 8> };
@group(0) @binding(0) var<uniform> grey: Grey;
@group(0) @binding(1) var drawn: texture_2d<f32>;
@vertex fn grey_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn grey_fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(drawn, vec2<i32>(at.xy), 0).rgb;
    for (var i = 0; i < 8; i++) {
        let k = grey.keep[i];
        if (at.x >= k.x && at.y >= k.y && at.x < k.z && at.y < k.w) { return vec4<f32>(c, 1.0); }
    }
    let l = dot(c, vec3<f32>(0.299, 0.587, 0.114));
    return vec4<f32>(mix(c, vec3<f32>(l), grey.amount.x), 1.0);
}
"#;

/// The pass: made for the first grey frame, dropped after the last.
pub struct GreyPass {
    pipe: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    ubuf: wgpu::Buffer,
    /// What the interface is drawn into.
    drawn: Option<(wgpu::Texture, wgpu::TextureView, wgpu::BindGroup)>,
}

impl GreyPass {
    pub fn new(d: &wgpu::Device, format: wgpu::TextureFormat) -> GreyPass {
        let label = Some("grey start");
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label,
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label,
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
            ],
        });
        let pipe_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label,
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label,
            layout: Some(&pipe_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("grey_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("grey_fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let ubuf = d.create_buffer(&wgpu::BufferDescriptor {
            label,
            size: 16 * (1 + KEPT as u64),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        GreyPass {
            pipe,
            layout,
            ubuf,
            drawn: None,
        }
    }

    /// The picture to draw the interface into, the size of the window.
    pub fn target(
        &mut self,
        d: &wgpu::Device,
        format: wgpu::TextureFormat,
        w: u32,
        h: u32,
    ) -> wgpu::TextureView {
        if self
            .drawn
            .as_ref()
            .is_none_or(|(t, ..)| (t.width(), t.height()) != (w, h))
        {
            let t = d.create_texture(&wgpu::TextureDescriptor {
                label: Some("grey start"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let v = t.create_view(&Default::default());
            let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("grey start"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.ubuf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&v),
                    },
                ],
            });
            self.drawn = Some((t, v, bind));
        }
        self.drawn.as_ref().expect("made above").1.clone()
    }

    /// That picture onto `to`, in greys.
    pub fn draw(
        &self,
        q: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        to: &wgpu::TextureView,
        grey: Grey,
    ) {
        let Some((_, _, bind)) = &self.drawn else {
            return;
        };
        let head = [grey.amount, 0.0, 0.0, 0.0];
        let bytes: Vec<u8> = head
            .iter()
            .chain(grey.keep.as_flattened())
            .flat_map(|v| v.to_le_bytes())
            .collect();
        q.write_buffer(&self.ubuf, 0, &bytes);
        let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
            label: Some("grey start"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: to,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, bind, &[]);
        pass.draw_list(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_three_seconds_then_fades_and_never_comes_back() {
        let t0 = Instant::now();
        let at = |s: f32| t0 + Duration::from_secs_f32(s);
        let mut g = GreyStart::Asked;
        assert_eq!((g.amount(t0), g.amount(at(2.9))), (1.0, 1.0));
        // Nothing is drawn meanwhile: one frame, when the colour starts.
        assert_eq!(g.next(at(2.0)), Some(Duration::from_secs(1)));
        let mut last = 1.0;
        for i in 1..30 {
            let a = g.amount(at(3.0 + i as f32 * 0.1));
            assert!(a < last && a > 0.0, "{i}: {a}");
            last = a;
        }
        assert_eq!(g.amount(at(6.0)), 0.0);
        assert_eq!(
            (g, g.next(at(6.0)), g.amount(t0)),
            (GreyStart::Over, None, 0.0)
        );
        // A map opened: from there, and one under way is left alone.
        let mut g = GreyStart::Asked;
        g.amount(t0);
        g.hurry(at(1.0));
        g.hurry(at(2.0));
        assert!((g.amount(at(2.5)) - 0.5).abs() < 1e-5);
        assert_eq!(GreyStart::Over.amount(t0), 0.0);
    }
}
