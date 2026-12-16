//! Glass brushes (`draw_glass_brushes`, Classic and Advanced alike): the
//! frame behind them, copied once before the first pane
//! (`_capture_glass_scene`), seen through each pane refracted, blurred by
//! its roughness and tinted, with a Fresnel edge and a glint
//! (`glass.vert` / `glass.frag`), blended over (`SRC_ALPHA`), back faces
//! culled, panes back to front. Python's unit cube is wound clockwise
//! outward, so for a box pane GL_BACK culls the faces towards the eye and
//! the far ones are drawn, seen from inside (their normals facing away);
//! a convex-geometry pane's mesh is wound the other way and shows its near
//! faces. Both are drawn as Python draws them. Advanced reads the copy as the display
//! colour it will be shown as and writes its result back as scene light
//! (`hdr.classic_source`).
//!
//! The panes (`fio_app::see_through`) are one vertex buffer, written when
//! a glass brush or the view's filters change; each vertex carries its
//! pane's colour and values, so a pane is one draw.

use std::ops::Range;

use fio_world::ObjectRef;

use super::{Build, ScenePass, Stage, Sync, View};

/// Position, normal, `glass_color`, `glass_params` (opacity, distortion,
/// refraction index, roughness, Fresnel).
const FLOATS: usize = 14;

pub struct Glass {
    /// `[classic, hd]` x `[box (far faces), convex (near faces)]`.
    pipes: [[wgpu::RenderPipeline; 2]; 2],
    buf: Option<wgpu::Buffer>,
    /// The frame copy's layout and sampler (`GL_LINEAR`, clamped), and its
    /// bind group with the copy's number.
    copy_layout: wgpu::BindGroupLayout,
    copy_samp: wgpu::Sampler,
    copy: Option<(u64, wgpu::BindGroup)>,
    /// Each pane drawn: its centre, whether convex, and its vertices.
    panes: Vec<([f64; 3], bool, Range<u32>)>,
    /// `(see_through.version, filtered_version)` taken.
    seen: Option<(u64, u64)>,
    version: u64,
}

impl Glass {
    pub fn new(b: &Build<'_>) -> Glass {
        let copy_layout = b.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glass"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let copy_samp = b.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("glass scene"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let module = b.module("glass", SHADER);
        let layout = b.layout("glass", &[&copy_layout]);
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Float32];
        let pipe = |entry: &str, format: wgpu::TextureFormat, cull: wgpu::Face| {
            b.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("glass"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("glass_vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (FLOATS * 4) as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attrs,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState { cull_mode: Some(cull), ..Default::default() },
                depth_stencil: Some(b.depth(false)),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Glass {
            pipes: [
                [pipe("glass_fs", b.scene_format, wgpu::Face::Front), pipe("glass_fs", b.scene_format, wgpu::Face::Back)],
                [pipe("glass_fs_hd", b.hdr_format, wgpu::Face::Front), pipe("glass_fs_hd", b.hdr_format, wgpu::Face::Back)],
            ],
            buf: None,
            copy_layout,
            copy_samp,
            copy: None,
            panes: Vec::new(),
            seen: None,
            version: 0,
        }
    }
}

impl ScenePass for Glass {
    fn name(&self) -> &'static str {
        "glass"
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let key = (s.scene.see_through.version, s.scene.filtered_version);
        if self.seen == Some(key) {
            return;
        }
        self.seen = Some(key);
        self.version += 1;
        self.panes.clear();
        let mut data: Vec<f32> = Vec::new();
        let filtered = &s.scene.filtered;
        for p in s.scene.see_through.glass.values() {
            if filtered.contains(&ObjectRef::Brush(p.handle)) {
                continue;
            }
            let first = (data.len() / FLOATS) as u32;
            for v in &p.tris {
                data.extend_from_slice(v);
                data.extend_from_slice(&p.colour);
                data.extend_from_slice(&p.params[..5]);
            }
            self.panes.push((p.centre, p.convex, first..(data.len() / FLOATS) as u32));
        }
        if data.is_empty() {
            self.buf = None;
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&data);
        if self.buf.as_ref().is_none_or(|b| b.size() < bytes.len() as u64) {
            self.buf = Some(s.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("glass"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        s.queue.write_buffer(self.buf.as_ref().expect("glass buffer"), 0, bytes);
        s.uploaded += bytes.len();
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Translucent]
    }

    fn reads_scene(&self) -> Option<Stage> {
        (!self.panes.is_empty()).then_some(Stage::Translucent)
    }

    fn scene_copy(&mut self, device: &wgpu::Device, colour: &wgpu::TextureView, _depth: &wgpu::TextureView, id: u64) {
        if self.copy.as_ref().is_some_and(|(seen, _)| *seen == id) {
            return;
        }
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass"),
            layout: &self.copy_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(colour) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.copy_samp) },
            ],
        });
        self.copy = Some((id, bind));
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let (Some(buf), Some((_, scene))) = (&self.buf, &self.copy) else { return };
        if self.panes.is_empty() {
            return;
        }
        // `_sort_slots_by_distance`: back to front across the ground, ties
        // in slot order.
        let cam = view.cam.pos.map(f64::from);
        let mut order: Vec<(f64, bool, &Range<u32>)> = self
            .panes
            .iter()
            .map(|(c, convex, r)| {
                let (dx, dz) = (c[0] - cam[0], c[2] - cam[2]);
                (dx * dx + dz * dz, *convex, r)
            })
            .collect();
        order.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let pipes = &self.pipes[view.hd as usize];
        let mut bound = None;
        for (_, convex, r) in order {
            if bound != Some(convex) {
                pass.set_pipeline(&pipes[convex as usize]);
                if bound.is_none() {
                    pass.set_bind_group(3, scene, &[]);
                    pass.set_vertex_buffer(0, buf.slice(..));
                }
                bound = Some(convex);
            }
            pass.draw(r.clone(), 0..1);
        }
    }
}

const SHADER: &str = r#"
@group(3) @binding(0) var scene_tex: texture_2d<f32>;
@group(3) @binding(1) var scene_samp: sampler;
struct GlassO {
    @builtin(position) pos: vec4<f32>,
    @location(0) wp: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) @interpolate(flat) colour: vec3<f32>,
    // opacity, distortion, refraction index, roughness; Fresnel.
    @location(3) @interpolate(flat) p: vec4<f32>,
    @location(4) @interpolate(flat) fresnel: f32,
};
@vertex fn glass_vs(@location(0) pos: vec3<f32>, @location(1) n: vec3<f32>, @location(2) colour: vec3<f32>,
                    @location(3) p: vec4<f32>, @location(4) fresnel: f32) -> GlassO {
    var o: GlassO;
    o.pos = u.vp * vec4<f32>(pos, 1.0);
    o.wp = pos;
    o.n = normalize(n);
    o.colour = colour;
    o.p = p;
    o.fresnel = fresnel;
    return o;
}
// `mat3(view) * v`: v in the view's axes (right, up, back).
fn glass_view3(v: vec3<f32>) -> vec3<f32> {
    let right = u.right.xyz;
    let up = u.up.xyz;
    return vec3<f32>(dot(right, v), dot(up, v), dot(cross(right, up), v));
}
fn glass_tone(x: vec3<f32>) -> vec3<f32> {
    return clamp(x * (1.0 + x / 16.0) / (1.0 + x), vec3<f32>(0.0), vec3<f32>(1.0));
}
// The copy at `uv`; in Advanced, the display colour it will be shown as
// (`fioSceneTex`).
fn glass_scene(uv: vec2<f32>, hd: bool) -> vec3<f32> {
    let c = textureSampleLevel(scene_tex, scene_samp, uv, 0.0).rgb;
    if (hd) {
        return pow(glass_tone(max(c, vec3<f32>(0.0)) * u.hd.x), vec3<f32>(1.0 / 2.2));
    }
    return c;
}
// `glass.frag`. GL's window y runs up and wgpu's down: the screen-space
// offsets' y is turned over, so a pane warps the picture the same way.
fn glass_colour(i: GlassO, hd: bool) -> vec4<f32> {
    let opacity = i.p.x;
    let distortion = i.p.y;
    let refraction = i.p.z;
    let roughness = i.p.w;
    let view_dir = normalize(u.cam.xyz - i.wp);
    let base_n = normalize(i.n);
    let ior = max(refraction, 1.0);
    let eta = 1.0 / ior;
    let straight = -view_dir;
    let refract_dir = refract(straight, base_n, eta);
    var delta = glass_view3(refract_dir - straight);
    let delta_len = length(delta);
    if (delta_len > 1.0e-5) {
        delta = delta / delta_len;
    } else {
        delta = vec3<f32>(0.0);
    }
    let scale = vec2<f32>(length(vec3<f32>(u.vp[0][0], u.vp[1][0], u.vp[2][0])),
                          length(vec3<f32>(u.vp[0][1], u.vp[1][1], u.vp[2][1])));
    let normal_view = normalize(glass_view3(base_n)).xy;
    let grazing = 1.0 - clamp(abs(dot(view_dir, base_n)), 0.0, 1.0);
    let refraction_warp = delta.xy * scale * (0.055 + 0.035 * grazing);
    let normal_warp = normal_view * (0.012 + 0.010 * grazing);
    let size = vec2<f32>(textureDimensions(scene_tex));
    let screen_uv = i.pos.xy / size;
    let offset = (refraction_warp + normal_warp) * distortion;
    let refract_uv = clamp(screen_uv + vec2<f32>(offset.x, -offset.y), vec2<f32>(0.001), vec2<f32>(0.999));
    let blur = roughness * 4.0 / size;
    var transmitted = glass_scene(refract_uv, hd);
    if (roughness > 0.001) {
        transmitted += glass_scene(clamp(refract_uv + vec2<f32>(blur.x, 0.0), vec2<f32>(0.001), vec2<f32>(0.999)), hd);
        transmitted += glass_scene(clamp(refract_uv - vec2<f32>(blur.x, 0.0), vec2<f32>(0.001), vec2<f32>(0.999)), hd);
        transmitted += glass_scene(clamp(refract_uv - vec2<f32>(0.0, blur.y), vec2<f32>(0.001), vec2<f32>(0.999)), hd);
        transmitted = transmitted / 4.0;
    }
    let filtered = transmitted * mix(vec3<f32>(1.0), i.colour, 0.35);
    let cos_theta = clamp(dot(view_dir, base_n), 0.0, 1.0);
    let r0 = (ior - 1.0) / (ior + 1.0);
    let f0 = r0 * r0;
    var fresnel = f0 + (1.0 - f0) * pow(1.0 - cos_theta, 5.0);
    fresnel = clamp(fresnel * i.fresnel, 0.0, 1.0);
    var rgb = mix(filtered, vec3<f32>(0.96, 0.99, 1.0), fresnel);
    let half_dir = normalize(view_dir + vec3<f32>(0.35, 0.9, 0.2));
    let shininess = mix(128.0, 12.0, roughness);
    let specular = pow(max(dot(base_n, half_dir), 0.0), shininess);
    rgb += vec3<f32>(specular * (0.15 + 0.55 * fresnel));
    let edge_alpha = fresnel * 0.65 + roughness * 0.20;
    let alpha = clamp(opacity + edge_alpha * (1.0 - opacity), 0.05, 1.0);
    return vec4<f32>(mix(rgb, u.fog_col.rgb, fog_amount(i.wp)), alpha);
}
@fragment fn glass_fs(i: GlassO) -> @location(0) vec4<f32> {
    return glass_colour(i, false);
}
@fragment fn glass_fs_hd(i: GlassO) -> @location(0) vec4<f32> {
    let c = glass_colour(i, true);
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}
"#;
