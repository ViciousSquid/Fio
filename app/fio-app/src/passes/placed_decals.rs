//! The level's placed decals (`renderer/forward/decals.py::draw_decals`, the
//! placed kinds of `decal.frag`), from `fio_app::placed_decals`' rows.
//!
//! Python's order: the images, stained into the surface's own light; the
//! emissive ones, painted over it in their own colours; both at
//! [`Stage::Decals`]. Then, over a copy of the frame with those in it, the
//! wet patches: the surface darker, reflecting what is on screen. They draw
//! first at [`Stage::Effects`], so the copy is taken in between.
//!
//! Every value a pixel's neighbours read (the surface's facing, the image's
//! mip level) is worked out before the first `discard`, as in `decal.frag`.

use fio_app::drawn::Draw as _;
use fio_app::graphics::Knob;
use fio_app::placed_decals::Row;

use super::{Both, Build, Read, Reads, ScenePass, Sides, Stage, Sync, View};

struct Pipes {
    stain: crate::later::RenderPipeline,
    emissive: crate::later::RenderPipeline,
    wet: crate::later::RenderPipeline,
}

pub struct PlacedDecals {
    queue: crate::uploads::Queue,
    pipes: Both<Pipes>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    ubuf: wgpu::Buffer,
    /// The images' array and its version; the group made with it.
    images: Option<(u64, wgpu::BindGroup)>,
    rows: wgpu::Buffer,
    counts: [u32; 3],
    seen: u64,
    /// They were left out (`Knob::Decals`): the rows are to be sent again.
    away: bool,
    /// How far the wet patches reflect (`decalfade`; 0: `reflections off`).
    fade: f32,
}

const ATTRS: [wgpu::VertexAttribute; 11] = wgpu::vertex_attr_array![
    0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
    4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
    8 => Float32x4, 9 => Float32x4, 10 => Float32x4
];

impl Pipes {
    fn new(b: &Build<'_>, layout: &wgpu::BindGroupLayout) -> Pipes {
        let d = b.device;
        let module = b.module("placed decals", SHADER);
        let pl = b.layout("placed decals", &[layout]);
        use wgpu::BlendFactor as F;
        let part = |src: F, dst: F| wgpu::BlendComponent {
            src_factor: src,
            dst_factor: dst,
            operation: wgpu::BlendOperation::Add,
        };
        let stain = wgpu::BlendState {
            color: part(F::Dst, F::OneMinusSrcAlpha),
            alpha: part(F::Zero, F::One),
        };
        let over = wgpu::BlendState {
            color: part(F::SrcAlpha, F::OneMinusSrcAlpha),
            alpha: part(F::Zero, F::One),
        };
        let pipe = |fs: &str, blend: wgpu::BlendState| {
            d.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("placed decals"),
                layout: Some(&pl),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("placed_vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Row>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &ATTRS,
                    })],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some(&b.fs(fs)),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: b.format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                // The box's far side, whatever stands before it: the eye may
                // be inside it.
                primitive: wgpu::PrimitiveState {
                    cull_mode: Some(wgpu::Face::Front),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    ..b.depth(false)
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Pipes {
            stain: pipe("stain_fs", stain),
            emissive: pipe("emissive_fs", over),
            wet: pipe("wet_fs", over),
        }
    }
}

impl PlacedDecals {
    pub fn new(b: &Build<'_>) -> PlacedDecals {
        let d = b.device;
        let entry = |binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType| {
            wgpu::BindGroupLayoutEntry {
                binding,
                visibility,
                ty,
                count: None,
            }
        };
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("placed decals"),
            entries: &[
                entry(
                    0,
                    fragment,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    fragment,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    fragment,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        PlacedDecals {
            queue: b.queue.clone(),
            pipes: Both::new(Pipes::new(b, &layout)),
            layout,
            sampler: d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("placed decals"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            }),
            ubuf: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("placed decals"),
                size: 48,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            images: None,
            rows: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("placed decals"),
                size: std::mem::size_of::<Row>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            counts: [0; 3],
            seen: 0,
            away: false,
            fade: 0.0,
        }
    }

    fn lit(&self) -> u32 {
        self.counts[0] + self.counts[1]
    }
}

impl ScenePass for PlacedDecals {
    fn name(&self) -> &'static str {
        "placed decals"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.pipes
            .set_advanced(b.map(|b| Pipes::new(b, &self.layout)));
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        let g = &s.scene.graphics;
        let mirrors = !s.scene.no_reflections && g.on(Knob::ScreenReflections);
        if !g.on(Knob::Decals) {
            // (Their pictures go too; back on, all is sent again.)
            (self.counts, self.images) = ([0; 3], None);
            (self.seen, self.away) = (u64::MAX, true);
            return;
        }
        let p = &mut s.scene.placed;
        self.fade = if !mirrors {
            0.0
        } else {
            p.fade.unwrap_or(FADE_END)
        };
        if p.version != self.seen {
            self.seen = p.version;
            self.counts = p.counts;
            // Those written since; all into a new buffer.
            let mut changed = p.take_changed();
            if std::mem::take(&mut self.away) {
                changed = 0..p.rows.len();
            }
            let size = std::mem::size_of::<fio_app::placed_decals::Row>();
            let bytes: &[u8] = bytemuck::cast_slice(&p.rows);
            if bytes.len() as u64 > self.rows.size() {
                changed = 0..p.rows.len();
                self.rows = s.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("placed decals"),
                    size: (bytes.len() as u64).next_power_of_two(),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            let bytes = &bytes[changed.start * size..changed.end * size];
            if !bytes.is_empty() {
                s.queue
                    .write_buffer(&self.rows, (changed.start * size) as u64, bytes);
            }
            s.uploaded += bytes.len();
        }
        if !p.layers.is_empty()
            && self
                .images
                .as_ref()
                .is_none_or(|(v, _)| *v != p.layers_version)
        {
            let layers: Vec<&[u8]> = p.layers.iter().map(|l| &l[..]).collect();
            let view =
                super::effects::upload(s.device, s.queue, (p.side, p.side), &layers, true, true);
            s.uploaded += layers.iter().map(|l| l.len()).sum::<usize>();
            let bind = s.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("placed decals"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.ubuf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.images = Some((p.layers_version, bind));
        }
    }

    fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let images = self.images.as_ref().map(|(v, _)| *v);
        (self.seen, images, self.fade.to_bits()).hash(&mut h);
        h.finish()
    }

    fn reads(&self, r: &mut Reads, _sides: &Sides) {
        if self.lit() > 0 {
            r.before(Stage::Decals, Read::DEPTH);
        }
        if self.counts[2] > 0 {
            r.before(Stage::Effects, Read::DEPTH | Read::COLOUR);
        }
    }

    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        if self.lit() + self.counts[2] == 0 {
            return;
        }
        let aspect = view.size[0] as f32 / view.size[1].max(1) as f32;
        let t = (view.cam.fov_y.to_radians() / 2.0).tan();
        let [c0, c1, c2, c3] = view.cam.cut_depth(aspect, view.far);
        let u: [f32; 12] = [
            self.fade,
            1.0 / (t * aspect),
            1.0 / t,
            0.0,
            view.cam.near,
            view.far,
            view.size[0] as f32,
            view.size[1] as f32,
            c0,
            c1,
            c2,
            c3,
        ];
        self.queue
            .write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u));
    }

    fn shown(&self, display: fio_app::brush_shapes::Display) -> bool {
        use fio_app::brush_shapes::Display;
        display != Display::SolidLit
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Decals, Stage::Effects]
    }

    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let Some((_, bind)) = &self.images else {
            return;
        };
        let p = self.pipes.of(view.hd);
        let [stain, emissive, wet] = self.counts;
        let runs = match stage {
            Stage::Decals => vec![(&p.stain, 0, stain), (&p.emissive, stain, stain + emissive)],
            _ => vec![(&p.wet, stain + emissive, stain + emissive + wet)],
        };
        for (pipe, from, to) in runs {
            if to > from {
                pass.set_pipeline(pipe);
                pass.set_bind_group(3, bind, &[]);
                pass.set_vertex_buffer(0, self.rows.slice(..));
                pass.draw_list(0..36, from..to);
            }
        }
    }
}

/// `decalfade`'s default: a wet patch reflects nothing from here on.
const FADE_END: f32 = 1536.0;

const SHADER: &str = r#"
// ---- Placed decals (passes/placed_decals.rs): decal.vert / decal.frag ----
struct PD { a: vec4<f32>, b: vec4<f32>, c: vec4<f32> };
@group(3) @binding(0) var<uniform> pd: PD;
@group(3) @binding(1) var pd_images: texture_2d_array<f32>;
@group(3) @binding(2) var pd_samp: sampler;
const PD_PICKED: vec3<f32> = vec3<f32>(1.0, 0.55, 0.1);

struct PDO {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i0: vec4<f32>,
    @location(1) @interpolate(flat) i1: vec4<f32>,
    @location(2) @interpolate(flat) i2: vec4<f32>,
    @location(3) @interpolate(flat) i3: vec4<f32>,
    @location(4) @interpolate(flat) params: vec4<f32>,
    @location(5) @interpolate(flat) tint: vec4<f32>,
    @location(6) @interpolate(flat) scale: vec4<f32>,
};
// The unit cube, 36 corners, each face counter-clockwise seen from outside.
fn pd_corner(vi: u32) -> vec3<f32> {
    let face = vi / 6u;
    let k = vi % 6u;
    var st = vec2<f32>(-0.5, -0.5);
    if (k == 1u) { st = vec2<f32>(0.5, -0.5); }
    if (k == 2u || k == 4u) { st = vec2<f32>(0.5, 0.5); }
    if (k == 5u) { st = vec2<f32>(-0.5, 0.5); }
    let axis = face % 3u;
    let sg = select(-1.0, 1.0, face < 3u);
    if (axis == 0u) { return vec3<f32>(sg * 0.5, sg * st.x, st.y); }
    if (axis == 1u) { return vec3<f32>(st.y, sg * 0.5, sg * st.x); }
    return vec3<f32>(sg * st.x, st.y, sg * 0.5);
}
@vertex fn placed_vs(@builtin(vertex_index) vi: u32,
                     @location(0) m0: vec4<f32>, @location(1) m1: vec4<f32>, @location(2) m2: vec4<f32>, @location(3) m3: vec4<f32>,
                     @location(4) i0: vec4<f32>, @location(5) i1: vec4<f32>, @location(6) i2: vec4<f32>, @location(7) i3: vec4<f32>,
                     @location(8) params: vec4<f32>, @location(9) tint: vec4<f32>, @location(10) scale: vec4<f32>) -> PDO {
    var o: PDO;
    o.pos = clip_of((mat4x4<f32>(m0, m1, m2, m3) * vec4<f32>(pd_corner(vi), 1.0)).xyz);
    o.i0 = i0; o.i1 = i1; o.i2 = i2; o.i3 = i3;
    o.params = params;
    o.tint = tint;
    o.scale = scale;
    return o;
}
fn pd_forward() -> vec3<f32> { return cross(u.up.xyz, u.right.xyz); }
// (`linear_depth` of the Effects pass.)
fn pd_linear(d: f32, uv: vec2<f32>) -> f32 {
    if (pd.c.w != 0.0) {
        let t = pd.c.w / (d - (pd.c.x * (uv.x * 2.0 - 1.0) + pd.c.y * (1.0 - uv.y * 2.0) + pd.c.z));
        return select(pd.b.y, min(t, pd.b.y), t > 0.0 && d < 1.0);
    }
    return pd.b.x * pd.b.y / (pd.b.y + d * (pd.b.x - pd.b.y));
}
fn pd_linear_at(uv: vec2<f32>) -> f32 { return pd_linear(pd_depth(uv), uv); }
fn pd_depth(uv: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(frame_depth));
    return textureLoad(frame_depth, clamp(vec2<i32>(uv * vec2<f32>(size)), vec2<i32>(0), size - 1), 0);
}
// What of the decal is on this pixel: its texel, how much of it (0: none),
// and the surface it is on.
struct Hit { texel: vec4<f32>, amount: f32, world: vec3<f32>, normal: vec3<f32>, uv: vec2<f32> };
fn pd_hit(i: PDO) -> Hit {
    let to_box = mat4x4<f32>(i.i0, i.i1, i.i2, i.i3);
    var h: Hit;
    h.uv = i.pos.xy / pd.b.zw;
    let depth = pd_depth(h.uv);
    let ndc = vec2<f32>(h.uv.x * 2.0 - 1.0, 1.0 - h.uv.y * 2.0);
    h.world = u.cam.xyz + pd_linear(depth, h.uv) * (pd_forward() + u.right.xyz * (ndc.x / pd.a.y) + u.up.xyz * (ndc.y / pd.a.z));
    let local = (to_box * vec4<f32>(h.world, 1.0)).xyz;
    h.normal = normalize(cross(dpdx(h.world), dpdy(h.world)));
    if (dot(h.normal, u.cam.xyz - h.world) < 0.0) { h.normal = -h.normal; }
    let facing = normalize((to_box * vec4<f32>(h.normal, 0.0)).xyz);
    let at = local.xy + facing.xy * local.z;
    let mirrored = (i.params.w - 2.0 * floor(i.params.w / 2.0)) > 0.5;
    let st = vec2<f32>(select(-at.x, at.x, mirrored) + 0.5, 0.5 - at.y) * i.scale.xy;
    h.texel = textureSampleGrad(pd_images, pd_samp, st, i32(i.params.x + 0.5), dpdx(st), dpdy(st));
    let ends = 1.0 - smoothstep(0.38, 0.5, abs(local.z));
    h.amount = h.texel.a * i.params.y * ends;
    if (depth >= 0.99999 || any(abs(local) > vec3<f32>(0.5)) || facing.z > 0.35 || any(abs(at) > vec2<f32>(0.5))
        || h.amount <= 0.004) {
        h.amount = 0.0;
    }
    return h;
}
fn pd_flag(i: PDO, f: f32) -> bool {
    let v = floor(i.params.w / f);
    return v - 2.0 * floor(v / 2.0) > 0.5;
}

// Stained, not painted: `dst * (rgb + 1 - a)`, a modulate 2x.
fn pd_stain(i: PDO, h: Hit) -> vec4<f32> {
    let picked = pd_flag(i, 2.0);
    var stain = h.texel.rgb * i.tint.rgb;
    if (picked) { stain = mix(stain, PD_PICKED, 0.5); }
    let colour = stain * (h.amount * 2.0);
    let over = max(colour.r, max(colour.g, colour.b)) - 1.0;
    if (pd_flag(i, 4.0) && !picked && over > 0.0) {
        // White words: the part past 1 goes in alpha, which a clamped
        // target would lose.
        return vec4<f32>(max(colour - over, vec3<f32>(0.0)), h.amount - over);
    }
    return vec4<f32>(colour, h.amount);
}
@fragment fn stain_fs(i: PDO) -> @location(0) vec4<f32> {
    let h = pd_hit(i);
    if (h.amount <= 0.0) { discard; }
    return pd_stain(i, h);
}
// The factor on a gamma-encoded frame, raised to 2.2 for the linear one. Paint
// has the surface's light and none of its own: Python's `display_to_scene`
// here made a factor just past 1 nearly 4, and bright colours glowed.
@fragment fn stain_fs_hd(i: PDO) -> @location(0) vec4<f32> {
    let h = pd_hit(i);
    if (h.amount <= 0.0) { discard; }
    let c = pd_stain(i, h);
    let m = pow(max(c.rgb + vec3<f32>(1.0 - c.a), vec3<f32>(0.0)), vec3<f32>(2.2));
    return vec4<f32>(m - vec3<f32>(1.0 - c.a), c.a);
}

// Emissive: in its own colours, whatever light falls there.
fn pd_emissive(i: PDO) -> vec4<f32> {
    let h = pd_hit(i);
    if (h.amount <= 0.0) { discard; }
    var lit = h.texel.rgb * i.tint.rgb;
    if (pd_flag(i, 2.0)) { lit = mix(lit, PD_PICKED, 0.5); }
    return vec4<f32>(lit, min(h.amount, 1.0));
}
@fragment fn emissive_fs(i: PDO) -> @location(0) vec4<f32> { return pd_emissive(i); }
@fragment fn emissive_fs_hd(i: PDO) -> @location(0) vec4<f32> {
    let c = pd_emissive(i);
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}

fn pd_hash3(v: vec3<f32>) -> vec3<f32> {
    var p = fract(v * vec3<f32>(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.xxy + p.yxx) * p.zyx);
}
fn pd_frame(uv: vec2<f32>) -> vec3<f32> { return textureSampleLevel(frame_colour, frame_samp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb; }
fn pd_uv(p: vec3<f32>) -> vec3<f32> {
    let c = clip_of(p);
    return vec3<f32>(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5, c.w);
}
// `marchReflection`: how far along `dir` the ray from `origin` meets
// something on screen, and how sure that is (0: it does not).
struct March { uv: vec2<f32>, s: f32, fade: f32 };
fn pd_march(origin: vec3<f32>, dir: vec3<f32>, z0: f32) -> March {
    var out = March(vec2<f32>(0.0), 0.0, 0.0);
    let rise = dot(dir, pd_forward());
    var stride = max(6.0, z0 * 0.06);
    var s = 0.0;
    var prev = 0.0;
    for (var i = 0; i < 10; i++) {
        prev = s;
        s += stride;
        stride *= 1.22;
        if (z0 + rise * s < 0.5) { break; }
        let q = pd_uv(origin + dir * s);
        if (any(q.xy < vec2<f32>(0.0)) || any(q.xy > vec2<f32>(1.0))) { break; }
        let d = pd_depth(q.xy);
        if (d >= 0.99999) { continue; }
        let gap = z0 + rise * s - pd_linear(d, q.xy);
        let thickness = clamp(stride * 1.5, 2.0, 48.0);
        if (gap > 0.0 && gap < thickness) {
            var lo = prev;
            var hi = s;
            for (var j = 0; j < 5; j++) {
                let mid = (lo + hi) * 0.5;
                if (z0 + rise * mid > pd_linear_at(pd_uv(origin + dir * mid).xy)) { hi = mid; } else { lo = mid; }
            }
            let at = pd_uv(origin + dir * hi).xy;
            if (z0 + rise * hi - pd_linear_at(at) > thickness) { return out; }
            let edge = smoothstep(vec2<f32>(0.0), vec2<f32>(0.08), at)
                     * smoothstep(vec2<f32>(0.0), vec2<f32>(0.08), vec2<f32>(1.0) - at);
            return March(at, hi, edge.x * edge.y * (1.0 - smoothstep(7.0, 10.0, f32(i))));
        }
    }
    return out;
}
// `glossyReflection`: the frame read across a cone that widens with the
// distance to what is reflected, smeared upright. (Python reads the frame
// copy's mipmaps; it has none here: a ring of taps.)
fn pd_glossy(at: vec2<f32>, s: f32, z0: f32, cone: f32) -> vec3<f32> {
    let r = min(s * cone * pd.a.z * 0.5 * pd.b.w / max(z0, 1.0), 128.0);
    let px = r / pd.b.zw;
    var sum = pd_frame(at) * 2.0;
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.7853982;
        let o = vec2<f32>(cos(a) * 0.6, sin(a) * 1.2) * px * select(0.5, 1.0, (k & 1) == 0);
        sum += pd_frame(at + o);
    }
    return sum / 10.0;
}
fn pd_wet(i: PDO) -> vec4<f32> {
    let h = pd_hit(i);
    if (h.amount <= 0.0) { discard; }
    let puddle = smoothstep(0.45, 0.9, h.texel.a);
    var colour = pd_frame(h.uv) * mix(0.6, 0.45, puddle) * i.tint.rgb;
    let away = length(h.world - u.cam.xyz);
    var fade = 0.0;
    if (pd.a.x > 0.0) { fade = 1.0 - smoothstep(pd.a.x * 0.6667, pd.a.x, away); }
    if (fade > 0.0) {
        let rough = mix(0.32, 0.015, puddle);
        let n = normalize(h.normal + (pd_hash3(floor(h.world * 4.0)) - 0.5) * rough);
        let toward = (h.world - u.cam.xyz) / away;
        let fresnel = 0.04 + 0.96 * pow(1.0 - clamp(dot(n, -toward), 0.0, 1.0), 5.0);
        let strength = mix(0.3, 0.95, puddle) * mix(0.6, 1.0, fresnel);
        let z0 = dot(h.world - u.cam.xyz, pd_forward());
        let m = pd_march(h.world, reflect(toward, n), z0);
        if (m.fade > 0.0) {
            let glossy = pd_glossy(m.uv, m.s, z0, mix(0.30, 0.12, puddle));
            let reach = 1.0 - 0.6 * smoothstep(0.0, 900.0, m.s);
            colour = mix(colour, glossy, m.fade * strength * fade * reach);
        }
    }
    return vec4<f32>(colour, min(h.amount, 1.0));
}
@fragment fn wet_fs(i: PDO) -> @location(0) vec4<f32> {
    let c = pd_wet(i);
    return vec4<f32>(select(c.rgb, mix(c.rgb, PD_PICKED, 0.35), pd_flag(i, 2.0)), c.a);
}
@fragment fn wet_fs_hd(i: PDO) -> @location(0) vec4<f32> {
    let c = pd_wet(i);
    return vec4<f32>(select(c.rgb, mix(c.rgb, display_to_scene(PD_PICKED), 0.35), pd_flag(i, 2.0)), c.a);
}
"#;
