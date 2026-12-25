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

use fio_app::drawn::{self, Draw as _};
use std::ops::Range;

use fio_world::ObjectRef;

use super::{Both, Build, Read, Reads, ScenePass, Sides, Stage, Sync, View};

/// Position, normal, `glass_color`, `glass_params` (opacity, distortion,
/// refraction index, roughness, Fresnel).
const FLOATS: usize = 14;

pub struct Glass {
    /// `[box (far faces), convex (near faces)]`.
    pipes: Both<[crate::later::RenderPipeline; 2]>,
    /// The same, of the frosted panes' depth ([`COVERS`]).
    covers: Both<[crate::later::RenderPipeline; 2]>,
    buf: Option<wgpu::Buffer>,
    /// Each pane drawn: its centre, whether convex, and its vertices.
    panes: Vec<([f64; 3], bool, Range<u32>)>,
    /// The frosted ones among them: whether convex, and their vertices.
    frosted: Vec<(bool, Range<u32>)>,
    /// All of them together (low corner, high corner).
    bounds: ([f32; 3], [f32; 3]),
    /// The glass's version and `filtered_version` taken.
    seen: Option<(u64, u64)>,
    version: u64,
    order: super::Order,
}

/// The roughness from which a pane covers what is behind it whole (the
/// shader's alpha is 1 there): it is put in the depth after the glass, so
/// that the GUI screens, which come after it, do not show through.
const COVERS: f32 = 0.3;

/// The panes' pipelines; with `covers`, those of their depth alone.
fn pipes(b: &Build<'_>, covers: bool) -> [crate::later::RenderPipeline; 2] {
    let module = b.module("glass", SHADER);
    // The frame copy is the view's (`frame_colour`, `GL_LINEAR`, clamped).
    let layout = b.layout("glass", &[]);
    let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Float32];
    [wgpu::Face::Front, wgpu::Face::Back].map(|cull| {
        b.device
            .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("glass"),
                layout: Some(&layout),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("glass_vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (FLOATS * 4) as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attrs,
                    })],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some(&if covers {
                        "glass_covers".into()
                    } else {
                        b.fs("glass_fs")
                    }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: b.format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: if covers {
                            wgpu::ColorWrites::empty()
                        } else {
                            wgpu::ColorWrites::ALL
                        },
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: Some(cull),
                    ..Default::default()
                },
                depth_stencil: Some(b.depth(covers)),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
    })
}

impl Glass {
    pub fn new(b: &Build<'_>) -> Glass {
        Glass {
            pipes: Both::new(pipes(b, false)),
            covers: Both::new(pipes(b, true)),
            buf: None,
            panes: Vec::new(),
            frosted: Vec::new(),
            bounds: ([0.0; 3], [0.0; 3]),
            seen: None,
            version: 0,
            order: Default::default(),
        }
    }
}

impl ScenePass for Glass {
    fn name(&self) -> &'static str {
        "glass"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.pipes.set_advanced(b.map(|b| pipes(b, false)));
        self.covers.set_advanced(b.map(|b| pipes(b, true)));
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let key = (
            s.scene.see_through.versions[fio_app::see_through::Kind::Glass as usize],
            s.scene.filtered_version,
        );
        if self.seen == Some(key) {
            return;
        }
        self.seen = Some(key);
        self.version += 1;
        self.panes.clear();
        self.frosted.clear();
        let mut data: Vec<f32> = Vec::new();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let filtered = &s.scene.filtered;
        fio_prof::tally::rows(s.scene.see_through.glass.len());
        for p in s.scene.see_through.glass.values() {
            if filtered.contains(&ObjectRef::Brush(p.handle)) {
                continue;
            }
            let first = (data.len() / FLOATS) as u32;
            for v in &p.tris {
                for k in 0..3 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
                data.extend_from_slice(v);
                data.extend_from_slice(&p.colour);
                data.extend_from_slice(&p.params[..5]);
            }
            let r = first..(data.len() / FLOATS) as u32;
            if p.params[3] >= COVERS {
                self.frosted.push((p.convex, r.clone()));
            }
            self.panes.push((p.centre, p.convex, r));
        }
        self.bounds = (lo, hi);
        if data.is_empty() {
            self.buf = None;
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&data);
        if self
            .buf
            .as_ref()
            .is_none_or(|b| b.size() < bytes.len() as u64)
        {
            self.buf = Some(s.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("glass"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        s.queue
            .write_buffer(self.buf.as_ref().expect("glass buffer"), 0, bytes);
        s.uploaded += bytes.len();
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn shown(&self, display: fio_app::brush_shapes::Display) -> bool {
        use fio_app::brush_shapes::Display;
        display != Display::Wireframe
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Translucent]
    }

    fn reads(&self, r: &mut Reads, sides: &Sides) {
        if !self.panes.is_empty() && sides.see(self.bounds.0, self.bounds.1) {
            r.before(Stage::Translucent, Read::COLOUR);
        }
    }

    /// `_sort_slots_by_distance`: back to front across the ground, ties in
    /// slot order.
    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        let (eye, panes) = (view.cam.pos, &self.panes);
        self.order.make(eye, self.version, panes.len(), |i| {
            super::across(panes[i].0, eye)
        });
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let Some(buf) = &self.buf else { return };
        if self.panes.is_empty() {
            return;
        }
        drawn::brushes(self.panes.len());
        let pipes = self.pipes.of(view.hd);
        let mut bound = None;
        for &i in self.order.of(view.cam.pos, self.version) {
            let (_, convex, r) = &self.panes[i as usize];
            let convex = *convex;
            if bound != Some(convex) {
                pass.set_pipeline(&pipes[convex as usize]);
                if bound.is_none() {
                    pass.set_vertex_buffer(0, buf.slice(..));
                }
                bound = Some(convex);
            }
            pass.draw_list(r.clone(), 0..1);
        }
    }

    fn covers(&self, view: &View<'_>) -> bool {
        !self.frosted.is_empty() && view.sides.see(self.bounds.0, self.bounds.1)
    }

    fn draw_covers(&self, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let Some(buf) = &self.buf else { return };
        drawn::brushes(self.frosted.len());
        pass.set_vertex_buffer(0, buf.slice(..));
        for (convex, r) in &self.frosted {
            pass.set_pipeline(&self.covers.of(view.hd)[usize::from(*convex)]);
            pass.draw_list(r.clone(), 0..1);
        }
    }
}

const SHADER: &str = r#"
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
    o.pos = clip_of(pos);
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
    let c = textureSampleLevel(frame_colour, frame_samp, uv, 0.0).rgb;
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
    let size = vec2<f32>(textureDimensions(frame_colour));
    let screen_uv = i.pos.xy / size;
    let offset = (refraction_warp + normal_warp) * distortion;
    let refract_uv = clamp(screen_uv + vec2<f32>(offset.x, -offset.y), vec2<f32>(0.001), vec2<f32>(0.999));
    var transmitted = glass_scene(refract_uv, hd);
    // Frosted: what is behind is spread over a disc, wider the rougher the
    // pane (a spiral of samples, turned from pixel to pixel so that it shows
    // no copies), and the pane itself scatters light: it turns milky, as
    // bright as what stands behind and before it. (Python's is four samples
    // `4 * roughness` pixels away, which does not read as frosted.)
    if (roughness > 0.001) {
        let reach = roughness * vec2<f32>(size.y / size.x, 1.0) * 0.045;
        let turn = fract(52.9829189 * fract(dot(i.pos.xy, vec2<f32>(0.06711056, 0.00583715)))) * 6.2831853;
        var sum = transmitted;
        for (var k = 0; k < 20; k++) {
            let r = sqrt((f32(k) + 0.5) / 20.0);
            let a = turn + f32(k) * 2.3999632;
            let at = refract_uv + vec2<f32>(cos(a), sin(a)) * r * reach;
            sum += glass_scene(clamp(at, vec2<f32>(0.001), vec2<f32>(0.999)), hd);
        }
        transmitted = sum / 21.0;
    }
    var filtered = transmitted * mix(vec3<f32>(1.0), i.colour, 0.35);
    let bright = dot(transmitted, vec3<f32>(0.2126, 0.7152, 0.0722));
    filtered = mix(filtered, i.colour * (0.22 + 0.78 * sqrt(max(bright, 0.0))), roughness * 0.55);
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
    if (beyond(i.wp)) { return vec4<f32>(0.0); }
    var alpha = clamp(opacity + edge_alpha * (1.0 - opacity), 0.05, 1.0);
    // (A frosted pane's own picture holds what is behind it: no sharp one through it.)
    alpha = mix(alpha, 1.0, smoothstep(0.0, 0.3, roughness));
    return vec4<f32>(mix(rgb, u.fog_col.rgb, fog_amount(i.wp)), alpha);
}
@fragment fn glass_covers() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}
@fragment fn glass_fs(i: GlassO) -> @location(0) vec4<f32> {
    return glass_colour(i, false);
}
@fragment fn glass_fs_hd(i: GlassO) -> @location(0) vec4<f32> {
    let c = glass_colour(i, true);
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}
"#;
