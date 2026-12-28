//! The portals' pass: each portal view (`fio_app::portal_views`), drawn by
//! the renderer into a target of its own, laid over its aperture in the 3D
//! view; then the apertures' shimmer (`engine/renderer/core/portal_shimmer.py`).
//!
//! Python cuts each aperture out of the frame with the stencil, draws the
//! whole scene again inside it from the virtual camera, and flattens the
//! depth there to the aperture's plane (`forward/portals.py`,
//! `hd_high/portals.py`). Here the virtual camera's frame is drawn first,
//! whole, into its own target (`gfx.rs`, the same stages with the
//! destination's plane as the near plane), and the aperture is one quad in
//! the 3D view at the end of the opaque stage that copies that frame's
//! pixels where it covers (`textureLoad` at its own pixel: the two frames
//! share the projection and the size), writing the aperture plane's depth
//! pulled in by `PORTAL_FLATTEN_OFFSET` (-1, -4) so a wall it is set in
//! stays behind it. No stencil in any pipeline, and the view is the same
//! picture.
//!
//! * A portal fading in or out shows its view at that opacity over what is
//!   behind it: the quad blends with the fade as its constant over the
//!   opaque world already drawn (Python lays a copy of the frame taken
//!   before the world's brushes over it, so it faded to the clear colour,
//!   not to the wall).
//! * Show Rim: the edge's pixels get the portal's colour at 0.55 of its
//!   fade, added (Python's `GL_LINE_LOOP` over the view), after the
//!   shimmer where it shimmers (Python's shimmer covers its rim but for
//!   the line's pixels outside the stencil: a dashed rim).
//! * A camera on the aperture (`straddle`) sees the view over the whole
//!   screen; elsewhere the quad is drawn depth-clamped where the device can
//!   (`unclipped_depth`), so the near plane does not cut it in the step
//!   before transit.
//! * Shimmer (Feather, Rim; Pulse): after the opaque stage, over a copy of
//!   the frame (`Read::COLOUR` before the decals), the quad mirrors what is
//!   just outside its nearest edge back across it, faded inward
//!   (`portal_shimmer._FRAG`; Advanced's rim colour as scene light). A
//!   fading portal's edge is the surroundings at full strength over the
//!   faded aperture, so it meets the wall at any opacity (Python scales
//!   the mirrored edge by the fade too, and a fading aperture showed a
//!   seam round it).
//!
//! The shader is appended to the 3D view's prelude: `u` (group 0) is the
//! view's, group 3 holds the portal's uniform (dynamic offset) and its view.

use crate::multisample::Sampled;
use crate::passes::{Both, Build};
use fio_app::drawn::Draw as _;
use fio_app::portal_views::{PortalRow, View, SHIMMER_FEATHER, SHIMMER_RIM};

pub const PORTAL_WGSL: &str = r#"
// ---- portal views (forward/portals.py, core/portal_shimmer.py) ----
struct PortalU {
    corner: array<vec4<f32>, 4>,
    // x the aperture's opacity, y 1 when straddled, z the clock, w the
    // shimmer style (1 feather, 2 rim).
    misc: vec4<f32>,
    // Unit edges (w: half width / half height).
    axis_x: vec4<f32>,
    axis_y: vec4<f32>,
    // Rim colour (w: the rim's strength, 0 for none), and the shimmer's
    // rim colour (w: 1 when it pulses).
    rim: vec4<f32>,
    shimmer: vec4<f32>,
    // A door of light's colour (w: how much of it is before the eye).
    glare: vec4<f32>,
    // The size of the picture the portal is shown in.
    size: vec4<f32>,
};
@group(3) @binding(0) var<uniform> pu: PortalU;
@group(3) @binding(1) var portal_view: texture_2d<f32>;
struct PO { @builtin(position) pos: vec4<f32>, @location(0) q: vec2<f32>, @location(1) world: vec3<f32> };
fn portal_corner_of(vi: u32) -> u32 {
    // Two triangles round the aperture (0 1 2, 0 2 3).
    var order = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    return order[vi];
}
@vertex fn portal_vs(@builtin(vertex_index) vi: u32) -> PO {
    let i = portal_corner_of(vi);
    let p = pu.corner[i].xyz;
    var o: PO;
    o.pos = clip_of(p);
    o.q = vec2<f32>(select(-1.0, 1.0, i == 1u || i == 2u), select(-1.0, 1.0, i >= 2u));
    o.world = p;
    return o;
}
// Straddled: the whole screen, nearest of all.
@vertex fn portal_full_vs(@builtin(vertex_index) vi: u32) -> PO {
    let x = f32((vi << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vi & 2u) * 2.0 - 1.0;
    var o: PO;
    o.pos = vec4<f32>(x, y, 0.0, 1.0);
    o.q = vec2<f32>(0.0);
    o.world = vec3<f32>(0.0);
    return o;
}
// Show Rim: the edge's pixels (one pixel in), the portal's colour added.
fn portal_rim(q: vec2<f32>) -> vec3<f32> {
    let e = (vec2<f32>(1.0) - abs(q)) / max(fwidth(q), vec2<f32>(1e-6));
    return select(vec3<f32>(0.0), pu.rim.rgb * pu.rim.w, pu.rim.w > 0.0 && min(e.x, e.y) < 1.0);
}
@fragment fn portal_fs(i: PO) -> @location(0) vec4<f32> {
    // (Of the picture's own size, or drawn with fewer pixels.)
    var c: vec3<f32>;
    if (all(vec2<f32>(textureDimensions(portal_view)) == pu.size.xy)) {
        c = textureLoad(portal_view, vec2<i32>(i.pos.xy), 0).rgb;
    } else {
        c = textureSampleLevel(portal_view, frame_samp, i.pos.xy / pu.size.xy, 0.0).rgb;
    }
    c = mix(c, pu.glare.rgb, pu.glare.w);
    // The rim (a shimmering aperture's is drawn over its shimmer).
    if (pu.misc.y < 0.5 && pu.misc.w < 0.5) { c += portal_rim(i.q); }
    return vec4<f32>(c, 1.0);
}
// The glow about a door of light, on the plane it stands in: it falls off
// from its edge.
const HALO: f32 = 0.75;
struct HO { @builtin(position) pos: vec4<f32>, @location(0) at: vec2<f32> };
@vertex fn halo_vs(@builtin(vertex_index) vi: u32) -> HO {
    let i = portal_corner_of(vi);
    let half_size = vec2<f32>(pu.axis_x.w, pu.axis_y.w);
    let out = HALO * min(half_size.x, half_size.y) * 2.0;
    let s = vec2<f32>(select(-1.0, 1.0, i == 1u || i == 2u), select(-1.0, 1.0, i >= 2u));
    var o: HO;
    o.pos = clip_of(pu.corner[i].xyz + out * (s.x * pu.axis_x.xyz + s.y * pu.axis_y.xyz));
    o.at = s * (half_size + out);
    return o;
}
@fragment fn halo_fs(i: HO) -> @location(0) vec4<f32> {
    let half_size = vec2<f32>(pu.axis_x.w, pu.axis_y.w);
    let d = length(max(abs(i.at) - half_size, vec2<f32>(0.0)));
    let far = HALO * min(half_size.x, half_size.y) * 2.0;
    if (d <= 0.0 || d >= far) { discard; }
    let t = d / far;
    let k = (0.55 * exp(-t * 14.0) + 0.3 * exp(-t * 4.5)) * (1.0 - t) * (1.0 - t);
    return vec4<f32>(pu.glare.rgb * k * pu.glare.w * pu.misc.x, 0.0);
}
fn shimmer_hash(p0: vec2<f32>) -> f32 {
    var p = fract(p0 * vec2<f32>(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}
fn shimmer_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(shimmer_hash(i), shimmer_hash(i + vec2<f32>(1.0, 0.0)), f.x),
               mix(shimmer_hash(i + vec2<f32>(0.0, 1.0)), shimmer_hash(i + vec2<f32>(1.0, 1.0)), f.x), f.y);
}
@fragment fn shimmer_fs(i: PO) -> @location(0) vec4<f32> {
    let half_size = vec2<f32>(pu.axis_x.w, pu.axis_y.w);
    let dist = (vec2<f32>(1.0) - abs(i.q)) * half_size;
    let on_x = dist.x < dist.y;
    let d = select(dist.y, dist.x, on_x);
    let out_dir = select(pu.axis_y.xyz * sign(i.q.y), pu.axis_x.xyz * sign(i.q.x), on_x);
    let hs = min(half_size.x, half_size.y);
    let t = d / max(hs, 1e-3);
    let time = pu.misc.z;
    var width = 1.0;
    if (pu.shimmer.w > 0.5) {
        let along = select(i.q.x * half_size.x, i.q.y * half_size.y, on_x);
        let breath = 0.5 + 0.5 * sin(time * 3.4);
        let flick = shimmer_noise(vec2<f32>(along * 0.045 + select(37.0, 0.0, on_x), time * 9.0)) * 0.65
                  + shimmer_noise(vec2<f32>(along * 0.11, time * 23.0)) * 0.35;
        width = (0.7 + 0.45 * breath) * (0.75 + 0.5 * flick);
    }
    let rim = portal_rim(i.q) * pu.misc.x;
    var a = 1.0 - smoothstep(0.0, 0.25 * width, t);
    let reach = 2.0 * d + 2.0;
    var glow = vec3<f32>(0.0);
    if (pu.misc.w > 1.5) {
        a = 1.0 - smoothstep(0.0, 0.22, t);
        let g = 1.0 - smoothstep(0.0, 0.06, abs(t - 0.05));
        glow = pu.shimmer.rgb * g * g * 0.35;
    }
    if (a <= 0.0 && max(rim.r, max(rim.g, rim.b)) <= 0.0) { discard; }
    let c = clip_of(i.world + out_dir * reach);
    let ndc = c.xy / max(c.w, 1e-4);
    let uv = clamp(vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5), vec2<f32>(0.0), vec2<f32>(1.0));
    let around = textureSampleLevel(frame_colour, frame_samp, uv, 0.0).rgb;
    // The surroundings at a over the aperture as it now is (its view at
    // the portal's opacity over the wall): the edge meets what is around
    // it at any opacity. The rim's glow at the portal's opacity.
    return vec4<f32>(around * a + glow * pu.misc.x + rim, a);
}
"#;

/// One portal's uniform (`PortalU`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PortalUniform {
    corner: [[f32; 4]; 4],
    misc: [f32; 4],
    axis_x: [f32; 4],
    axis_y: [f32; 4],
    rim: [f32; 4],
    shimmer: [f32; 4],
    glare: [f32; 4],
    size: [f32; 4],
}

const UNIFORM_SIZE: u64 = std::mem::size_of::<PortalUniform>() as u64;

/// `PORTAL_FLATTEN_OFFSET` / the shimmer's `_OFFSET`: `glPolygonOffset(-1, -4)`.
const FLATTEN: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: -4,
    slope_scale: -1.0,
    clamp: 0.0,
};

/// A door of light's own light, `colour` as the frame holds it: in Advanced
/// brighter than anything lit, so that it glows, and between that and the
/// colour as the lamps take it, as the floor before it is.
fn door_of(colour: [f32; 3], lamp: [f32; 3], level: f64) -> [f32; 3] {
    let level = level as f32;
    if colour == lamp {
        return colour.map(|c| (c * (0.6 + 0.5 * level)).min(1.0));
    }
    std::array::from_fn(|k| (0.7 * colour[k] + 0.3 * lamp[k]) * 4.0 * level)
}

/// One aperture drawn this frame.
struct Drawn {
    offset: u32,
    fade: f64,
    straddle: bool,
    shimmer: bool,
    halo: bool,
    bind: wgpu::BindGroup,
}

struct Pipes {
    /// The aperture quad, the straddled screen, the shimmer.
    quad: Sampled,
    full: Sampled,
    /// (After the sky: always at one sample a pixel.)
    shimmer: Sampled,
    /// A door of light's glow.
    halo: Sampled,
}

impl Pipes {
    fn new(b: &Build<'_>, layout: &wgpu::BindGroupLayout) -> Pipes {
        // A portal's aperture is drawn unclipped by the near plane, where
        // the card can.
        let clamp = (b.device.features()).contains(wgpu::Features::DEPTH_CLIP_CONTROL);
        let device = b.device;
        let module = &b.module("portals", PORTAL_WGSL);
        let pl = b.layout("portal", &[layout]);
        // Colour: the view at the fade (the blend constant) over what is
        // drawn; alpha: 1 (Advanced: a surface that reflects nothing).
        let fade_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Constant,
                dst_factor: wgpu::BlendFactor::OneMinusConstant,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        // The shimmer: premultiplied over the frame, its alpha kept.
        let shimmer_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let pipe = |label: &str,
                    vs: &str,
                    fs: &str,
                    blend,
                    depth: wgpu::DepthStencilState,
                    unclipped: bool| {
            let again = b.again("portals", || PORTAL_WGSL.to_string());
            Sampled::new(
                device,
                again,
                &crate::later::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pl),
                    vertex: crate::later::VertexState {
                        module,
                        entry_point: Some(vs),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(crate::later::FragmentState {
                        module,
                        entry_point: Some(fs),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: b.format,
                            blend: Some(blend),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        unclipped_depth: unclipped,
                        ..Default::default()
                    },
                    depth_stencil: Some(depth),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let depth = |write: bool, compare, bias| wgpu::DepthStencilState {
            format: b.depth_format,
            depth_write_enabled: Some(write),
            depth_compare: Some(compare),
            stencil: Default::default(),
            bias,
        };
        use wgpu::CompareFunction::{Always, LessEqual};
        let quad = pipe(
            "portal view",
            "portal_vs",
            "portal_fs",
            fade_blend,
            depth(true, LessEqual, FLATTEN),
            clamp,
        );
        let full = pipe(
            "portal view (straddled)",
            "portal_full_vs",
            "portal_fs",
            fade_blend,
            depth(true, Always, Default::default()),
            false,
        );
        // After the opaque stage the depth is read-only (passes.rs).
        let shimmer = pipe(
            "portal shimmer",
            "portal_vs",
            "shimmer_fs",
            shimmer_blend,
            depth(false, LessEqual, FLATTEN),
            clamp,
        );
        let halo = pipe(
            "door of light",
            "halo_vs",
            "halo_fs",
            shimmer_blend,
            depth(false, LessEqual, FLATTEN),
            clamp,
        );
        Pipes {
            quad,
            full,
            shimmer,
            halo,
        }
    }
}

pub struct PortalPass {
    layout: wgpu::BindGroupLayout,
    pipes: Both<Pipes>,
    align: u64,
    ubuf: wgpu::Buffer,
    drawn: Vec<Drawn>,
}

impl PortalPass {
    pub fn new(b: &Build<'_>) -> PortalPass {
        let device = b.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("portal"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let align = (device.limits().min_uniform_buffer_offset_alignment as u64).max(UNIFORM_SIZE);
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("portal uniforms"),
            size: align * fio_app::portal_views::MAX_PORTALS as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        PortalPass {
            pipes: Both::new(Pipes::new(b, &layout)),
            layout,
            align,
            ubuf,
            drawn: Vec::new(),
        }
    }

    /// As `ScenePass::advanced`.
    pub fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.pipes
            .set_advanced(b.map(|b| Pipes::new(b, &self.layout)));
    }

    /// This frame's apertures: `views` with the targets they were drawn
    /// into (`pictures[i]`), `clock` the renderers' clock (the pulse),
    /// `size` that of the picture they are shown in,
    /// `scene_light(c)` a display colour as the frame holds it (Advanced:
    /// scene light). Nothing drawn when `views` is empty.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        rows: &[PortalRow],
        views: &[View],
        pictures: &[&wgpu::TextureView],
        clock: f64,
        size: [u32; 2],
        scene_light: impl Fn([f32; 3]) -> [f32; 3],
    ) {
        self.drawn.clear();
        let mut bytes = vec![0u8; (self.align * views.len() as u64) as usize];
        for (i, (v, picture)) in views.iter().zip(pictures).enumerate() {
            let r = &rows[v.aperture];
            let c = r.corners();
            let f = |p: [f64; 3], w: f32| [p[0] as f32, p[1] as f32, p[2] as f32, w];
            let ex: [f64; 3] = std::array::from_fn(|k| c[1][k] - c[0][k]);
            let ey: [f64; 3] = std::array::from_fn(|k| c[3][k] - c[0][k]);
            let (w, h) = (
                ex.iter().map(|v| v * v).sum::<f64>().sqrt(),
                ey.iter().map(|v| v * v).sum::<f64>().sqrt(),
            );
            let unit =
                |e: [f64; 3], l: f64, half: f64| f(e.map(|v| v / l.max(1e-6)), (0.5 * half) as f32);
            let fade = v.fade.clamp(0.0, 1.0);
            let shimmer = (r.shimmer == SHIMMER_FEATHER || r.shimmer == SHIMMER_RIM)
                && w > 1e-6
                && h > 1e-6
                && r.glare.is_none()
                && !v.straddle;
            let pulse = r.shimmer_pulse && r.shimmer == SHIMMER_FEATHER;
            let sc = if r.shimmer == SHIMMER_RIM {
                scene_light(r.color)
            } else {
                r.color
            };
            let rim = scene_light(r.color);
            let light = r.glare.map_or([0.0; 3], |g| {
                door_of(scene_light(r.color), r.color, g.level)
            });
            let u = PortalUniform {
                corner: c.map(|p| f(p, 1.0)),
                misc: [
                    fade as f32,
                    v.straddle as u8 as f32,
                    (clock % 3600.0) as f32,
                    r.shimmer as f32,
                ],
                axis_x: unit(ex, w, w),
                axis_y: unit(ey, h, h),
                rim: [rim[0], rim[1], rim[2], if r.show_rim { 0.55 } else { 0.0 }],
                shimmer: [sc[0], sc[1], sc[2], pulse as u8 as f32],
                glare: [light[0], light[1], light[2], v.glare as f32],
                size: [size[0] as f32, size[1] as f32, 0.0, 0.0],
            };
            let at = (self.align * i as u64) as usize;
            bytes[at..at + UNIFORM_SIZE as usize].copy_from_slice(bytemuck::bytes_of(&u));
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("portal"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.ubuf,
                            offset: 0,
                            size: wgpu::BufferSize::new(UNIFORM_SIZE),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(picture),
                    },
                ],
            });
            self.drawn.push(Drawn {
                offset: (self.align * i as u64) as u32,
                fade,
                straddle: v.straddle,
                shimmer,
                halo: v.glare > 0.001 && !v.straddle,
                bind,
            });
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.ubuf, 0, &bytes);
        }
    }

    /// Whether an aperture of this frame shimmers (its frame copy is read
    /// before the decals).
    pub fn shimmers(&self) -> bool {
        self.drawn.iter().any(|d| d.shimmer)
    }

    /// The apertures, at the end of the opaque stage (groups 0..2 bound).
    pub fn draw_views(&self, pass: &mut wgpu::RenderPass<'_>, hd: bool, samples: u32) {
        if self.drawn.is_empty() {
            return;
        }
        let p = self.pipes.of(hd);
        for d in &self.drawn {
            pass.set_pipeline(if d.straddle { &p.full } else { &p.quad }.at(samples));
            pass.set_blend_constant(wgpu::Color {
                r: d.fade,
                g: d.fade,
                b: d.fade,
                a: d.fade,
            });
            pass.set_bind_group(3, &d.bind, &[d.offset]);
            pass.draw_list(0..if d.straddle { 3 } else { 6 }, 0..1);
        }
    }

    /// The shimmer, before the decals: group 2 holds the frame's copy. And
    /// the glow about the doors of light, which reads none.
    pub fn draw_shimmer(&self, pass: &mut wgpu::RenderPass<'_>, hd: bool) {
        for d in self.drawn.iter().filter(|d| d.halo) {
            pass.set_pipeline(self.pipes.of(hd).halo.at(1));
            pass.set_bind_group(3, &d.bind, &[d.offset]);
            pass.draw_list(0..6, 0..1);
        }
        for d in self.drawn.iter().filter(|d| d.shimmer) {
            pass.set_pipeline(self.pipes.of(hd).shimmer.at(1));
            pass.set_bind_group(3, &d.bind, &[d.offset]);
            pass.draw_list(0..6, 0..1);
        }
    }

    pub fn free_samples(&mut self) {
        for p in self.pipes.all_mut() {
            p.quad.free();
            p.full.free();
        }
    }

    pub fn clear(&mut self) {
        self.drawn.clear();
    }
}

#[cfg(test)]
mod tests {
    use crate::gfx::Camera;

    /// Column-major `m * [p, 1]`, then depth `z / w`.
    fn depth(m: &[f32; 16], p: [f32; 3]) -> (f32, f32) {
        let r = |k: usize| m[k] * p[0] + m[4 + k] * p[1] + m[8 + k] * p[2] + m[12 + k];
        (r(2) / r(3), r(3))
    }

    #[test]
    fn the_oblique_near_plane_is_the_portal() {
        // Looking down -z from the origin; the destination's plane x = 5
        // facing +x, a slant across the view.
        let mut cam = Camera {
            pos: [0.0; 3],
            yaw: -std::f32::consts::FRAC_PI_2,
            pitch: 0.0,
            fov_y: 90.0,
            near: 0.1,
            view: None,
            clip: None,
        };
        let plain = cam.view_proj(1.5, 1000.0);
        let n = [0.8f32, 0.0, -0.6];
        let at = [5.0f32, 0.0, -50.0];
        let d = -(n[0] * at[0] + n[2] * at[2]);
        cam.clip = Some([n[0], n[1], n[2], d]);
        let m = cam.view_proj(1.5, 1000.0);
        // On the plane: depth 0; in front of it: inside; behind: clipped.
        let (z, w) = depth(&m, at);
        assert!(z.abs() < 1e-4 && w > 0.0, "{z}");
        let on = [at[0] + 0.6 * 3.0, 7.0, at[2] + 0.8 * 3.0];
        assert!(depth(&m, on).0.abs() < 1e-3);
        let front = [at[0] + n[0] * 10.0, 0.0, at[2] + n[2] * 10.0];
        let (z, _) = depth(&m, front);
        assert!(z > 0.0 && z < 1.0, "{z}");
        let behind = [at[0] - n[0] * 10.0, 0.0, at[2] - n[2] * 10.0];
        assert!(depth(&m, behind).0 < 0.0);
        // x and y as the plain projection's: the same picture.
        for p in [front, [3.0, -2.0, -80.0]] {
            let xy = |m: &[f32; 16]| {
                let r = |k: usize| m[k] * p[0] + m[4 + k] * p[1] + m[8 + k] * p[2] + m[12 + k];
                [r(0) / r(3), r(1) / r(3)]
            };
            assert_eq!(xy(&m), xy(&plain));
        }
    }
}
