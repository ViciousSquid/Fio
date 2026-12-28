//! Advanced's HDR frame and how it is finished (`postfx.py`), after the
//! opaque world is drawn into the floating-point target with its surfaces'
//! data beside it:
//!
//! 1. the resolve ([`Post::resolve`]): ambient occlusion from the depth
//!    buffer (`hd_ao.rs`) and screen-space reflections (`hd_ssr.rs`) onto
//!    the opaque frame, into a second HDR texture the blended passes then
//!    draw onto (Python's `colour` / `resolved` swap);
//! 2. the finish ([`Post::finish`]): bloom (`hd_bloom.rs`), the sun's shafts,
//!    the compose pass (exposure, the tone curve, contrast, saturation,
//!    vignette, film grain from Python's own noise texture, `hd_noise.rs`),
//!    and FXAA into the view.
//!
//! Every texture a view needs is made with its [`HdTarget`], when the view
//! first draws an Advanced frame at a size; every bind group with it. A
//! drawn frame writes one uniform block ([`Frame`]); an undrawn one
//! (nothing changed) costs nothing.
//!
//! The shaders keep Python's GL conventions (uv and `gl_FragCoord` from the
//! bottom left): `gl_uv`, `gl_frag` and `depth_at` convert, so dithers,
//! spirals and the grain land on the same pixels as Python's.

use fio_app::drawn::{Begin as _, Draw as _};
use fio_app::hd::Effects;

/// The surfaces' data beside the HDR colour (`postfx._postfx_allocate`:
/// `data`, RGBA16F): octahedral normal (world), sky light, roughness.
pub const DATA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The display picture between the compose pass and FXAA.
const LDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The bloom chain. Python's is R11F_G11F_B10F, which wgpu renders to only
/// with an optional feature: half floats keep more of each value.
const BLOOM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The occlusion with each texel's distance (RG16F), and the 8-bit masks
/// (the blurred occlusion, the shafts).
const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// What every post shader shares: the uniform block, the bindings, the
/// full-screen triangle and the GL-convention helpers.
const POST_COMMON: &str = r#"
struct PU {
    // P00, P11; A = far / (near - far), B = near * far / (near - far):
    // a depth d (0..1) is at view z = -B / (d + A).
    proj: vec4<f32>,
    size: vec4<f32>,      // the frame: w, h, 1 / w, 1 / h
    right: vec4<f32>,     // the view's axes in the world (rows of the view matrix: right, up, -forward)
    up: vec4<f32>,
    fwd: vec4<f32>,
    ao: vec4<f32>,        // radius, bias, intensity, radius in pixels at unit distance
    turn: vec4<f32>,      // cos, sin of the turn between two taps; of half of it
    half: vec4<f32>,      // half size w, h; occlusion taps
    resolve: vec4<f32>,   // occlusion strength, reflections on, env top mip, colour top mip
    resolve2: vec4<f32>,  // probe, march steps, gain on the environment map
    indoor: vec4<f32>,    // what a reflection sees where no sky light reaches
    fallback: vec4<f32>,  // ... where the frame has no answer and the sky is hidden
    bloom: vec4<f32>,     // threshold, knee (of the exposed picture)
    compose: vec4<f32>,   // exposure, bloom, saturation, contrast
    compose2: vec4<f32>,  // vignette, grain, shafts on, time
    tint: vec4<f32>,
    sun_colour: vec4<f32>,
    sun: vec4<f32>,       // the sun on screen (GL uv), strength, aspect
    fxaa: vec4<f32>,      // texel x, y; enabled; 1: compose is the last pass
    // A portal's or a mirror's view, cut at its plane: what a depth stands
    // for there (`Camera::cut_depth`); zeros where the view is not cut.
    cut: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: PU;
@group(0) @binding(1) var t0: texture_2d<f32>;
@group(0) @binding(2) var t1: texture_2d<f32>;
@group(0) @binding(3) var t2: texture_2d<f32>;
@group(0) @binding(4) var t3: texture_2d<f32>;
@group(0) @binding(5) var t4: texture_2d<f32>;
@group(0) @binding(6) var depth: texture_depth_2d;
@group(0) @binding(7) var lin: sampler;
@group(0) @binding(8) var rep: sampler;
struct FO { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn full_vs(@builtin(vertex_index) vi: u32) -> FO {
    let x = f32((vi << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vi & 2u) * 2.0 - 1.0;
    var o: FO;
    o.pos = vec4<f32>(x, y, 0.0, 1.0);
    o.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return o;
}
fn gl_uv(i: FO) -> vec2<f32> { return vec2<f32>(i.uv.x, 1.0 - i.uv.y); }
// gl_FragCoord in a target `height` pixels high.
fn gl_frag(i: FO, height: f32) -> vec2<f32> { return vec2<f32>(i.pos.x, height - i.pos.y); }
fn dither(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}
fn to_lin(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)); }
fn enc(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)); }
// The depth at GL uv, nearest and clamped to the edge (Python's depth
// texture is GL_NEAREST, CLAMP_TO_EDGE).
fn depth_at(uv: vec2<f32>) -> f32 {
    let s = vec2<i32>(textureDimensions(depth));
    let q = vec2<i32>(floor(vec2<f32>(uv.x, 1.0 - uv.y) * vec2<f32>(s)));
    return textureLoad(depth, clamp(q, vec2<i32>(0), s - 1), 0);
}
// fioViewPos: the view position of a depth sample.
fn view_pos(uv: vec2<f32>, d: f32) -> vec3<f32> {
    let at = uv * 2.0 - 1.0;
    var z = -u.proj.w / (d + u.proj.z);
    if (u.cut.w != 0.0) { z = -u.cut.w / (d - (u.cut.x * at.x + u.cut.y * at.y + u.cut.z)); }
    return vec3<f32>(at / u.proj.xy * -z, z);
}
fn view_at(uv: vec2<f32>) -> vec3<f32> { return view_pos(uv, depth_at(uv)); }
// Without what does not shine (passes.rs `NO_BLOOM`: alpha below nought).
fn unmarked(t: vec4<f32>) -> vec3<f32> { return enc(t.rgb * clamp(1.0 + 2.0 * t.a, 0.0, 1.0)); }
// A bilinear read of t0 (linear light) as Python's filter reads its
// gamma-encoded frame: four texels encoded, then blended (uv as wgpu's).
fn enc_bilinear(uv: vec2<f32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(t0));
    let x = uv * vec2<f32>(size) - 0.5;
    let b = floor(x);
    let f = x - b;
    let q = vec2<i32>(b);
    let last = size - 1;
    let a = unmarked(textureLoad(t0, clamp(q, vec2<i32>(0), last), 0));
    let c = unmarked(textureLoad(t0, clamp(q + vec2<i32>(1, 0), vec2<i32>(0), last), 0));
    let d = unmarked(textureLoad(t0, clamp(q + vec2<i32>(0, 1), vec2<i32>(0), last), 0));
    let e = unmarked(textureLoad(t0, clamp(q + vec2<i32>(1, 1), vec2<i32>(0), last), 0));
    return mix(mix(a, c, f.x), mix(d, e, f.x), f.y);
}
"#;

/// COMPOSE_FRAG and FXAA_FRAG.
const FINISH_WGSL: &str = r#"
fn tone(x: vec3<f32>) -> vec3<f32> {
    return clamp(x * (1.0 + x / 16.0) / (1.0 + x), vec3<f32>(0.0), vec3<f32>(1.0));
}
// Bloom, shafts, exposure, tone mapping, grade, vignette and grain;
// display-encoded, with luma in alpha for the anti-aliasing pass. t0 the
// frame, t1 the bloom, t2 the shafts, t3 the noise.
@fragment fn compose_fs(i: FO) -> @location(0) vec4<f32> {
    // The HDR frame holds linear light (fs_hd): no decode. Read at this
    // pixel exactly, so a load, not a filtered sample.
    var colour = textureLoad(t0, vec2<i32>(i.pos.xy), 0).rgb;
    if (u.compose.y > 0.0) { colour += textureSampleLevel(t1, lin, i.uv, 0.0).rgb * u.compose.y; }
    if (u.compose2.z > 0.5) { colour += u.sun_colour.rgb * textureSampleLevel(t2, lin, i.uv, 0.0).r; }
    colour *= u.tint.rgb * u.compose.x;
    colour = tone(colour);
    // Grade on the display-referred image: contrast about mid grey, then
    // saturation about luma.
    colour = pow(colour, vec3<f32>(1.0 / 2.2));
    colour = clamp((colour - 0.5) * u.compose.w + 0.5, vec3<f32>(0.0), vec3<f32>(1.0));
    let luma = dot(colour, vec3<f32>(0.299, 0.587, 0.114));
    colour = clamp(mix(vec3<f32>(luma), colour, u.compose.z), vec3<f32>(0.0), vec3<f32>(1.0));
    // (Off, neither is worked out: `Knob::Vignette`, `Knob::FilmGrain`.)
    let from_centre = i.uv - 0.5;
    if (u.compose2.x > 0.0) { colour *= 1.0 - u.compose2.x * smoothstep(0.25, 1.1, dot(from_centre, from_centre) * 2.4); }
    // The grain: Python's noise texture at gl_FragCoord / 256, drifting
    // with the frame's time.
    let at = gl_frag(i, u.size.y) / 256.0 + vec2<f32>(u.compose2.w * 7.31, u.compose2.w * 3.17);
    if (u.compose2.y > 0.0) {
        let grain = textureSampleLevel(t3, rep, at, 0.0).r - 0.5;
        colour += grain * u.compose2.y * (1.0 - luma * 0.6);
    }
    colour = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(colour, select(dot(colour, vec3<f32>(0.299, 0.587, 0.114)), 1.0, u.fxaa.w > 0.5));
}
// Whether t0 has its luma in alpha, as compose_fs leaves it. Classic's
// picture has not (`EdgeFilter`): worked out here, its own alpha kept.
const LUMA_IN_ALPHA: bool = true;
fn with_luma(t: vec4<f32>) -> vec4<f32> {
    if (LUMA_IN_ALPHA) { return t; }
    return vec4<f32>(t.rgb, dot(t.rgb, vec3<f32>(0.299, 0.587, 0.114)));
}
fn at(uv: vec2<f32>) -> vec4<f32> { return with_luma(textureSampleLevel(t0, lin, uv, 0.0)); }
// A pixel exactly (clamped to the picture, as the clamp sampler is).
fn px(q: vec2<i32>) -> vec4<f32> {
    return with_luma(textureLoad(t0, clamp(q, vec2<i32>(0), vec2<i32>(textureDimensions(t0)) - 1), 0));
}
@fragment fn fxaa_fs(i: FO) -> @location(0) vec4<f32> {
    let q = vec2<i32>(i.pos.xy);
    let centre = px(q);
    var alpha = 1.0;
    if (!LUMA_IN_ALPHA) { alpha = textureLoad(t0, q, 0).a; }
    if (u.fxaa.z < 0.5) { return vec4<f32>(centre.rgb, alpha); }
    let tx = u.fxaa.xy;
    let luma_nw = px(q + vec2<i32>(-1, -1)).a;
    let luma_ne = px(q + vec2<i32>(1, -1)).a;
    let luma_sw = px(q + vec2<i32>(-1, 1)).a;
    let luma_se = px(q + vec2<i32>(1, 1)).a;
    let luma_m = centre.a;
    let luma_min = min(luma_m, min(min(luma_nw, luma_ne), min(luma_sw, luma_se)));
    let luma_max = max(luma_m, max(max(luma_nw, luma_ne), max(luma_sw, luma_se)));
    if (luma_max - luma_min < max(0.0312, luma_max * 0.125)) { return vec4<f32>(centre.rgb, alpha); }
    var dir = vec2<f32>(-((luma_nw + luma_ne) - (luma_sw + luma_se)), (luma_nw + luma_sw) - (luma_ne + luma_se));
    let reduce = max((luma_nw + luma_ne + luma_sw + luma_se) * 0.03125, 0.0078125);
    let scale = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
    dir = clamp(dir * scale, vec2<f32>(-8.0), vec2<f32>(8.0)) * tx;
    let a = 0.5 * (at(i.uv + dir * (1.0 / 3.0 - 0.5)) + at(i.uv + dir * (2.0 / 3.0 - 0.5)));
    let b = a * 0.5 + 0.25 * (at(i.uv - dir * 0.5) + at(i.uv + dir * 0.5));
    if (b.a < luma_min || b.a > luma_max) { return vec4<f32>(a.rgb, alpha); }
    return vec4<f32>(b.rgb, alpha);
}
"#;

/// The uniform block's size in floats (`PU`: 20 vec4).
const PU_FLOATS: usize = 20 * 4;

/// What one drawn Advanced frame's post passes are given.
pub struct Frame {
    pub fx: Effects,
    /// The final exposure (`hd_graphics.final_exposure`).
    pub exposure: f64,
    pub look: fio_app::hd::Look,
    /// The camera's axes: forward, right, up (`Camera::basis`).
    pub basis: [[f32; 3]; 3],
    /// The projection's `P00`, `P11` and its depth terms `A`, `B`
    /// (`Camera::view_proj`'s).
    pub proj: [f32; 4],
    /// `Camera::cut_depth`: zeros but for a portal's or a mirror's view.
    pub cut: [f32; 4],
    pub size: [u32; 2],
    /// Seconds since the renderer started, for the grain's drift
    /// (`_env_time`; taken `% 64`).
    pub time: f64,
    /// What a reflection finds where no sky light reaches
    /// (`_env_indoor_colour`) and where the frame has no answer and the
    /// sky is hidden (`_env_reflect_fallback`), linear.
    pub indoor: [f64; 3],
    pub fallback: [f64; 3],
    /// The reflections' map is a probe's: what its texels are multiplied
    /// by (`HdEnv::probe_gain`), else 0.
    pub probe: f64,
}

impl Frame {
    /// The sun on screen and its shafts' strength, when shafts are drawn.
    pub(crate) fn sun(&self) -> Option<([f64; 2], f64)> {
        let sun = self.look.sun?;
        if self.fx.sun_shafts <= 0.0 {
            return None;
        }
        let [f, s, u] = self.basis.map(|v| v.map(f64::from));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let v = [dot(s, sun.dir), dot(u, sun.dir), -dot(f, sun.dir)];
        crate::hd_bloom::sun_on_screen(v, self.proj[0] as f64, self.proj[1] as f64)
            .filter(|s| s.1 > 0.0)
    }

    fn uniforms(&self) -> [f32; PU_FLOATS] {
        let [w, h] = self.size;
        let (hw, hh) = ((w / 2).max(1), (h / 2).max(1));
        let [f, s, up] = self.basis;
        let fx = &self.fx;
        let (ao, turn) = crate::hd_ao::params(fx.ao_taps, self.proj[1], h);
        let thr = fio_app::hd::BLOOM_THRESHOLD / self.exposure.max(1e-6);
        let l = &self.look;
        let tint = l.compose_tint();
        let sun = self.sun();
        let sun_rgb = l.sun.map_or([0.0; 3], |s| s.rgb.map(|v| v as f32));
        let (sun_uv, strength) = sun.unwrap_or(([0.0; 2], 0.0));
        let levels = (w.max(h).max(1) as f64).log2().floor();
        let indoor = self.indoor.map(|v| v as f32);
        let fallback = self.fallback.map(|v| v as f32);
        let v = [
            self.proj,
            [w as f32, h as f32, 1.0 / w as f32, 1.0 / h as f32],
            [s[0], s[1], s[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [f[0], f[1], f[2], 0.0],
            ao,
            turn,
            [hw as f32, hh as f32, fx.ao_taps as f32, 0.0],
            [
                if fx.ambient_occlusion > 0.0 {
                    fx.ambient_occlusion as f32
                } else {
                    0.0
                },
                if fx.reflections { 1.0 } else { 0.0 },
                (512f64.log2() - if self.probe > 0.0 { 3.0 } else { 2.0 }) as f32,
                (fio_app::hd::REFLECTION_MAX_LOD as f64).min(levels) as f32,
            ],
            if self.probe > 0.0 {
                [1.0, fx.ssr_steps as f32, self.probe as f32, 0.0]
            } else {
                [0.0, fx.ssr_steps as f32, 1.0, 0.0]
            },
            [indoor[0], indoor[1], indoor[2], 0.0],
            [fallback[0], fallback[1], fallback[2], 0.0],
            [thr as f32, (thr * 0.5).max(1e-3) as f32, 0.0, 0.0],
            [
                self.exposure as f32,
                if fx.bloom > 0.0 {
                    (fx.bloom * fio_app::hd::BLOOM_GAIN) as f32
                } else {
                    0.0
                },
                l.saturation,
                l.contrast,
            ],
            [
                l.vignette,
                l.grain,
                if sun.is_some() { 1.0 } else { 0.0 },
                (self.time % 64.0) as f32,
            ],
            [tint[0], tint[1], tint[2], 0.0],
            [sun_rgb[0], sun_rgb[1], sun_rgb[2], 0.0],
            [
                sun_uv[0] as f32,
                sun_uv[1] as f32,
                (fx.sun_shafts * strength) as f32,
                (w as f64 / h as f64) as f32,
            ],
            [
                1.0 / w as f32,
                1.0 / h as f32,
                1.0,
                if fx.fxaa { 0.0 } else { 1.0 },
            ],
            self.cut,
        ];
        let mut out = [0.0; PU_FLOATS];
        for (k, row) in v.iter().enumerate() {
            out[k * 4..k * 4 + 4].copy_from_slice(row);
        }
        out
    }
}

struct Pipes {
    ao: crate::later::RenderPipeline,
    ao_blur: crate::later::RenderPipeline,
    mip0: crate::later::RenderPipeline,
    mip: crate::later::RenderPipeline,
    resolve: crate::later::RenderPipeline,
    bloom_down0: crate::later::RenderPipeline,
    bloom_down: crate::later::RenderPipeline,
    bloom_up: crate::later::RenderPipeline,
    shafts: crate::later::RenderPipeline,
    compose_ldr: crate::later::RenderPipeline,
    compose_out: crate::later::RenderPipeline,
    fxaa: crate::later::RenderPipeline,
}

/// Advanced's full-screen passes and what they share.
pub struct Post {
    layout: wgpu::BindGroupLayout,
    pipes: Pipes,
    ubuf: wgpu::Buffer,
    lin: wgpu::Sampler,
    rep: wgpu::Sampler,
    noise: wgpu::TextureView,
    /// The environment map reflections fall back on (hd_env.rs).
    env: wgpu::TextureView,
    dummy: wgpu::TextureView,
    hdr_format: wgpu::TextureFormat,
}

fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    mips: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("hd post"),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        // COPY_SRC: the passes that read the frame mid-way copy the HDR
        // targets.
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn level_view(t: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: level,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

impl Post {
    pub fn new(
        device: &crate::later::Device,
        hdr_format: wgpu::TextureFormat,
        out_format: wgpu::TextureFormat,
        env: wgpu::TextureView,
        noise: wgpu::TextureView,
    ) -> Post {
        let tex = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let smp = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hd post"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex(1),
                tex(2),
                tex(3),
                tex(4),
                tex(5),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                smp(7),
                smp(8),
            ],
        });
        let source = [
            POST_COMMON,
            crate::hd_ao::AO_WGSL,
            crate::hd_ssr::SSR_WGSL,
            crate::hd_bloom::BLOOM_WGSL,
            FINISH_WGSL,
        ]
        .concat();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hd post"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hd post"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |fs: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pl),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("full_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let add = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        let pipes = Pipes {
            ao: pipe("ao_fs", AO_FORMAT, None),
            ao_blur: pipe("ao_blur_fs", MASK_FORMAT, None),
            mip0: pipe("mip0_fs", hdr_format, None),
            mip: pipe("mip_fs", hdr_format, None),
            resolve: pipe("resolve_fs", hdr_format, None),
            bloom_down0: pipe("bloom_down0_fs", BLOOM_FORMAT, None),
            bloom_down: pipe("bloom_down_fs", BLOOM_FORMAT, None),
            bloom_up: pipe("bloom_up_fs", BLOOM_FORMAT, Some(add)),
            shafts: pipe("shafts_fs", MASK_FORMAT, None),
            compose_ldr: pipe("compose_fs", LDR_FORMAT, None),
            compose_out: pipe("compose_fs", out_format, None),
            fxaa: pipe("fxaa_fs", out_format, None),
        };
        let sampler = |mode: wgpu::AddressMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("hd post"),
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        Post {
            layout,
            pipes,
            ubuf: uniform_buffer(device),
            lin: sampler(wgpu::AddressMode::ClampToEdge),
            rep: sampler(wgpu::AddressMode::Repeat),
            noise,
            env,
            dummy: texture(device, [1, 1], hdr_format, 1).create_view(&Default::default()),
            hdr_format,
        }
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        t: [Option<&wgpu::TextureView>; 5],
        depth: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let tv = |k: usize| wgpu::BindingResource::TextureView(t[k].unwrap_or(&self.dummy));
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hd post"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: tv(0),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: tv(1),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: tv(2),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: tv(3),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: tv(4),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Sampler(&self.lin),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::Sampler(&self.rep),
                },
            ],
        })
    }

    /// Another map for the reflections: the targets made before still read
    /// the last one, and must be made again.
    pub fn set_env(&mut self, env: wgpu::TextureView) {
        self.env = env;
    }

    /// The HD frame's targets for a view of `size`, reading `depth` (the
    /// view's depth buffer, which must allow texture binding).
    pub fn target(
        &self,
        device: &wgpu::Device,
        size: [u32; 2],
        depth: &wgpu::TextureView,
        preset: &fio_app::hd::HdPreset,
    ) -> HdTarget {
        let [w, h] = size;
        let half = [(w / 2).max(1), (h / 2).max(1)];
        // What the preset has off is never drawn into, nor read: a texel.
        let of = |on: bool, size: [u32; 2]| if on { size } else { [1, 1] };
        let (occludes, reflects) = (preset.ambient_occlusion > 0.0, preset.reflections);
        let blooms = preset.bloom > 0.0;
        let view = |t: wgpu::Texture| t.create_view(&Default::default());
        let hdr = view(texture(device, size, self.hdr_format, 1));
        let resolved = view(texture(
            device,
            of(occludes || reflects, size),
            self.hdr_format,
            1,
        ));
        let data = view(texture(device, size, DATA_FORMAT, 1));
        let ao = view(texture(device, of(occludes, half), AO_FORMAT, 1));
        let ao_blur = view(texture(device, of(occludes, half), MASK_FORMAT, 1));
        let shafts = view(texture(
            device,
            of(preset.sun_shafts > 0.0, half),
            MASK_FORMAT,
            1,
        ));
        let ldr = view(texture(device, of(preset.fxaa, size), LDR_FORMAT, 1));
        let levels = if reflects {
            crate::hd_ssr::chain_levels(w, h)
        } else {
            1
        };
        let chain_tex = texture(device, of(reflects, half), self.hdr_format, levels);
        let chain: Vec<_> = (0..levels).map(|k| level_view(&chain_tex, k)).collect();
        let chain_all = view(chain_tex);
        let [bw, bh] = of(blooms, size);
        let bloom: Vec<_> = crate::hd_bloom::level_sizes(bw, bh)
            .into_iter()
            .map(|s| view(texture(device, s, BLOOM_FORMAT, 1)))
            .collect();
        let b = |t: [Option<&wgpu::TextureView>; 5]| self.bind(device, t, depth);
        let mips = (0..chain.len())
            .map(|k| {
                if k == 0 {
                    b([Some(&hdr), None, None, None, None])
                } else {
                    b([Some(&chain[k - 1]), None, None, None, None])
                }
            })
            .collect();
        let bg = Groups {
            plain: b([None; 5]),
            ao_blur: b([Some(&ao), None, None, None, None]),
            mips,
            resolve: b([
                Some(&hdr),
                Some(&data),
                Some(&ao_blur),
                Some(&self.env),
                Some(&chain_all),
            ]),
            bloom0: [
                b([Some(&hdr), None, None, None, None]),
                b([Some(&resolved), None, None, None, None]),
            ],
            bloom: bloom
                .iter()
                .map(|v| b([Some(v), None, None, None, None]))
                .collect(),
            compose: [
                b([
                    Some(&hdr),
                    Some(&bloom[0]),
                    Some(&shafts),
                    Some(&self.noise),
                    None,
                ]),
                b([
                    Some(&resolved),
                    Some(&bloom[0]),
                    Some(&shafts),
                    Some(&self.noise),
                    None,
                ]),
            ],
            fxaa: b([Some(&ldr), None, None, None, None]),
        };
        HdTarget {
            hdr,
            resolved,
            data,
            ao,
            ao_blur,
            shafts,
            ldr,
            chain,
            bloom,
            bg,
        }
    }

    /// The post passes' uniforms for a frame about to be drawn, and the
    /// environment map's colour when it changed (a clear, as Python clears
    /// `_env_map` to `_env_ground`).
    pub fn begin(&mut self, queue: &crate::uploads::Queue, frame: &Frame) {
        let u = frame.uniforms();
        queue.write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u));
    }

    /// `_postfx_resolve`: occlusion and reflections from `x.hdr` into
    /// `x.resolved`. Returns whether it ran (the blended passes then draw
    /// onto `x.resolved`, else onto `x.hdr`).
    pub fn resolve(&self, enc: &mut wgpu::CommandEncoder, x: &HdTarget, fx: &Effects) -> bool {
        if !fx.resolves() {
            return false;
        }
        let p = &self.pipes;
        if fx.ambient_occlusion > 0.0 {
            draw(enc, "hd ao", &x.ao, &p.ao, &x.bg.plain);
            draw(enc, "hd ao blur", &x.ao_blur, &p.ao_blur, &x.bg.ao_blur);
        }
        if fx.reflections {
            // Blurrier levels of the frame, for rough reflections.
            for (k, level) in x.chain.iter().enumerate() {
                draw(
                    enc,
                    "hd mips",
                    level,
                    if k == 0 { &p.mip0 } else { &p.mip },
                    &x.bg.mips[k],
                );
            }
        }
        draw(enc, "hd resolve", &x.resolved, &p.resolve, &x.bg.resolve);
        true
    }

    /// `_postfx_end`: bloom, shafts, compose and FXAA into `out`. `resolved`
    /// as [`Post::resolve`] returned.
    pub fn finish(
        &self,
        enc: &mut wgpu::CommandEncoder,
        x: &HdTarget,
        frame: &Frame,
        resolved: bool,
        out: &wgpu::TextureView,
    ) {
        let p = &self.pipes;
        let fx = &frame.fx;
        let which = resolved as usize;
        if fx.bloom > 0.0 {
            // Down the chain, then back up, each level added to the next.
            for (k, level) in x.bloom.iter().enumerate() {
                let (pipe, bind) = if k == 0 {
                    (&p.bloom_down0, &x.bg.bloom0[which])
                } else {
                    (&p.bloom_down, &x.bg.bloom[k - 1])
                };
                draw(enc, "hd bloom down", level, pipe, bind);
            }
            for k in (1..x.bloom.len()).rev() {
                full(enc, "hd bloom up", &x.bloom[k - 1], None, |pass| {
                    pass.set_pipeline(&p.bloom_up);
                    pass.set_bind_group(0, &x.bg.bloom[k], &[]);
                    pass.draw_list(0..3, 0..1);
                });
            }
        }
        if frame.sun().is_some() {
            draw(enc, "hd shafts", &x.shafts, &p.shafts, &x.bg.plain);
        }
        if fx.fxaa {
            draw(
                enc,
                "hd compose",
                &x.ldr,
                &p.compose_ldr,
                &x.bg.compose[which],
            );
            draw(enc, "hd fxaa", out, &p.fxaa, &x.bg.fxaa);
        } else {
            draw(enc, "hd compose", out, &p.compose_out, &x.bg.compose[which]);
        }
    }
}

/// FXAA over Classic's finished picture (the console's `antialiasing 1`):
/// [`Post`]'s own shader, reading a picture without luma in its alpha. It is
/// Classic's, and needs nothing of Advanced's. Made
/// when first asked for.
pub struct EdgeFilter {
    pipe: crate::later::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    lin: wgpu::Sampler,
    format: wgpu::TextureFormat,
}

/// The picture Classic draws into while the filter is on, and its reading.
pub struct EdgeTarget {
    pub view: wgpu::TextureView,
    bind: wgpu::BindGroup,
}

impl EdgeFilter {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> EdgeFilter {
        let own = "const LUMA_IN_ALPHA: bool = ";
        let wgsl = [POST_COMMON, FINISH_WGSL]
            .concat()
            .replace(&format!("{own}true"), &format!("{own}false"));
        let device = crate::later::Device::new(device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("edge filter"),
            source: wgpu::ShaderSource::Wgsl(wgsl.into()),
        });
        // Of what the finish binds, what `fxaa_fs` reads.
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let own_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("edge filter"),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    7,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("edge filter"),
            bind_group_layouts: &[Some(&own_layout)],
            immediate_size: 0,
        });
        let lin = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("edge filter"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pipe = device.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("edge filter"),
            layout: Some(&layout),
            vertex: crate::later::VertexState {
                module: &module,
                entry_point: Some("full_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(crate::later::FragmentState {
                module: &module,
                entry_point: Some("fxaa_fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        EdgeFilter {
            pipe,
            layout: own_layout,
            lin,
            format,
        }
    }

    /// A picture of `size` for a view.
    pub fn target(
        &self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        size: [u32; 2],
    ) -> EdgeTarget {
        let view = texture(device, size, self.format, 1).create_view(&Default::default());
        // Of the block the shader reads `fxaa` alone, the last row but one.
        let mut u = [0.0f32; PU_FLOATS];
        let row = PU_FLOATS - 8..PU_FLOATS - 4;
        u[row].copy_from_slice(&[1.0 / size[0] as f32, 1.0 / size[1] as f32, 1.0, 0.0]);
        let ubuf = uniform_buffer(device);
        queue.write_buffer(&ubuf, 0, bytemuck::cast_slice(&u));
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("edge filter"),
            layout: &self.layout,
            entries: &[
                entry(0, ubuf.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(&view)),
                entry(7, wgpu::BindingResource::Sampler(&self.lin)),
            ],
        });
        EdgeTarget { view, bind }
    }

    pub fn draw(&self, enc: &mut wgpu::CommandEncoder, from: &EdgeTarget, out: &wgpu::TextureView) {
        draw(enc, "edge filter", out, &self.pipe, &from.bind);
    }
}

fn uniform_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("hd post"),
        size: (PU_FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// One full-screen pass into `view`: cleared to `clear`, or loaded.
fn full(
    enc: &mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    clear: Option<wgpu::Color>,
    body: impl FnOnce(&mut wgpu::RenderPass<'_>),
) {
    let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    body(&mut pass);
}

/// A full-screen triangle of `pipe` over the whole of `view`.
fn draw(
    enc: &mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    pipe: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
) {
    full(enc, label, view, Some(wgpu::Color::BLACK), |pass| {
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, bind, &[]);
        pass.draw_list(0..3, 0..1);
    });
}

struct Groups {
    /// Uniforms and depth only (occlusion, shafts).
    plain: wgpu::BindGroup,
    ao_blur: wgpu::BindGroup,
    mips: Vec<wgpu::BindGroup>,
    resolve: wgpu::BindGroup,
    /// The bloom's first level from the frame: unresolved, resolved.
    bloom0: [wgpu::BindGroup; 2],
    /// Reading each bloom level.
    bloom: Vec<wgpu::BindGroup>,
    compose: [wgpu::BindGroup; 2],
    fxaa: wgpu::BindGroup,
}

/// Advanced's frame for one view size (`_postfx_allocate`).
pub struct HdTarget {
    /// The scene colour the opaque world is drawn into (linear light; alpha
    /// marks a surface the reflections trace, with its reflectance).
    pub hdr: wgpu::TextureView,
    /// The resolve's output, which the blended passes draw onto.
    pub resolved: wgpu::TextureView,
    /// The surfaces' data (`DATA_FORMAT`), the opaque world's second target.
    pub data: wgpu::TextureView,
    ao: wgpu::TextureView,
    ao_blur: wgpu::TextureView,
    shafts: wgpu::TextureView,
    ldr: wgpu::TextureView,
    chain: Vec<wgpu::TextureView>,
    bloom: Vec<wgpu::TextureView>,
    bg: Groups,
}

#[cfg(test)]
mod tests {
    use super::*;

    const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
    const OUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    fn device() -> Option<(wgpu::Device, crate::uploads::Queue)> {
        // The depth texture is read with textureLoad. wgpu's OpenGL/GLSL
        // translator cannot lower that operation on depth textures, so test
        // the native primary backends (Vulkan, Metal or DX12) instead.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
        eprintln!(
            "Post-processing test backend: {:?}",
            adapter.get_info().backend
        );
        let (d, q) = pollster::block_on(adapter.request_device(&Default::default())).ok()?;
        let q = crate::uploads::Queue::new(&d, q);
        Some((d, q))
    }

    /// One frame through every post pass: the HDR target cleared to
    /// `level` (linear), its depth half near and half sky. Returns the
    /// output's pixels (RGBA8, rows top down).
    fn run(
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        post: &mut Post,
        fx: Effects,
        level: f64,
    ) -> Vec<u8> {
        let (w, h) = (64u32, 48u32);
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth = depth_tex.create_view(&Default::default());
        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out = out_tex.create_view(&Default::default());
        let x = post.target(device, [w, h], &depth, &fio_app::hd::HD_HIGH);
        let frame = Frame {
            fx,
            exposure: 1.0,
            look: fio_app::hd::Look {
                vignette: 0.0,
                grain: 0.0,
                ..Default::default()
            },
            basis: [[0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            proj: [
                1.0,
                1.333,
                4096.0 / (0.1 - 4096.0),
                0.1 * 4096.0 / (0.1 - 4096.0),
            ],
            cut: [0.0; 4],
            size: [w, h],
            time: 0.0,
            indoor: [0.01; 3],
            fallback: [0.01; 3],
            probe: 0.0,
        };
        let mut enc = device.create_command_encoder(&Default::default());
        post.begin(queue, &frame);
        {
            let _pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &x.hdr,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: level,
                                g: level,
                                b: level,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &x.data,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.5),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
        }
        let resolved = post.resolve(&mut enc, &x, &frame.fx);
        post.finish(&mut enc, &x, &frame, resolved, &out);
        let bpr = 256u32;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (bpr * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            out_tex.as_image_copy(),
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
        queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        let data = buf.slice(..).get_mapped_range().expect("mapped").to_vec();
        data
    }

    /// Every post pipeline and bind group is valid, and the passes do what
    /// they are for: bloom brightens a bright frame, and nothing else
    /// changes a flat frame at the default look (no occlusion on a plane
    /// facing the eye, nothing marked for a reflection).
    /// What Settings > Advanced has off is given a texel, not a picture: how
    /// many of a frame's targets are full, by switch.
    #[test]
    fn a_target_nobody_draws_into_is_a_texel() {
        use fio_app::graphics::{Graphics, Knob};
        let Some((device, queue)) = device() else {
            eprintln!("no adapter: skipped");
            return;
        };
        let env = texture(&device, [1, 1], HDR, 1).create_view(&Default::default());
        let noise = crate::hd_env::noise_texture(&device, &queue);
        let post = Post::new(&crate::later::Device::new(&device), HDR, OUT, env, noise);
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 64,
                height: 48,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth = depth.create_view(&Default::default());
        let full = |off: &[Knob]| {
            let mut g = Graphics::default();
            off.iter().for_each(|k| g.set(*k, 0.0));
            let preset = g.limit(fio_app::hd::HD_HIGH);
            let x = post.target(&device, [64, 48], &depth, &preset);
            let own = [
                &x.hdr,
                &x.resolved,
                &x.data,
                &x.ao,
                &x.ao_blur,
                &x.shafts,
                &x.ldr,
            ];
            let all = own.into_iter().chain(&x.chain).chain(&x.bloom);
            // (A chain's levels are views of one texture.)
            all.filter(|v| v.texture().width() > 1).count()
        };
        let (levels, blooms) = (
            crate::hd_ssr::chain_levels(64, 48) as usize,
            crate::hd_bloom::level_sizes(64, 48)
                .iter()
                .filter(|s| s[0] > 1)
                .count(),
        );
        let all = 7 + levels + blooms;
        assert_eq!(full(&[]), all);
        assert_eq!(full(&[Knob::AmbientOcclusion]), all - 2);
        assert_eq!(full(&[Knob::ScreenReflections]), all - levels);
        // Both: nor what they are resolved into.
        let both = [Knob::AmbientOcclusion, Knob::ScreenReflections];
        assert_eq!(full(&both), all - 3 - levels);
        assert_eq!(full(&[Knob::Bloom]), all - blooms);
        assert_eq!(full(&[Knob::SunShafts]), all - 1);
    }

    #[test]
    fn post_passes_run() {
        let Some((device, queue)) = device() else {
            eprintln!("no adapter: skipped");
            return;
        };
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let env = texture(&device, [1, 1], HDR, 1).create_view(&Default::default());
        let later = crate::later::Device::new(&device);
        let mut post = Post::new(
            &later,
            HDR,
            OUT,
            env,
            crate::hd_env::noise_texture(&device, &queue),
        );
        let all = Effects::new(&fio_app::hd::Look::default(), &fio_app::hd::HD_HIGH);
        let none = Effects {
            bloom: 0.0,
            ambient_occlusion: 0.0,
            reflections: false,
            fxaa: false,
            ..all
        };
        let a = run(&device, &queue, &mut post, all, 1.5);
        let b = run(&device, &queue, &mut post, none, 1.5);
        let c = run(&device, &queue, &mut post, all, 0.05);
        let d = run(&device, &queue, &mut post, none, 0.05);
        let error = pollster::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
        let mid = |p: &[u8]| p[24 * 256 + 32 * 4] as i32;
        // 1.5 is past the threshold (1.0 at exposure 1): it blooms.
        assert!(mid(&a) > mid(&b), "{} {}", mid(&a), mid(&b));
        // 0.05 is far under it: the same picture.
        assert!((mid(&c) - mid(&d)).abs() <= 1, "{} {}", mid(&c), mid(&d));
    }
}
