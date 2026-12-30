//! wgpu renderer. The scene's pools (`fio_app::scene`) live in GPU buffers
//! updated by sub-range; each view (3D, Top, Front, Side) renders into its
//! own offscreen target, shown as an egui image, and is drawn again only
//! when its camera, its size or the scene changed: an idle editor frame
//! re-renders no view and uploads nothing. Then egui onto the surface.

use crate::multisample::{Multi, Resolver, Sampled};
use crate::tex_arrays::{Array, Arrays, Fit};
use fio_app::brush_shapes::Display;
use fio_app::drawn::{self, Begin as _, Draw as _};
use fio_app::graphics::{Graphics, Knob};
use fio_app::scene::{Pool, Scene, Uploads, CABLE_CASTER};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use winit::window::Window;

/// Classic dark background (placeholder: no Classic palette exists in Rust yet).
pub const CLASSIC_BG: wgpu::Color = wgpu::Color {
    r: 0.08,
    g: 0.09,
    b: 0.11,
    a: 1.0,
};
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// egui samples user textures as Rgba8Unorm.
const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Brush textures are sampled as stored (no sRGB decode), as Python's
/// `GL_RGBA` textures are.
const TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The 3D view's shader: Classic's `textured.frag` / `lit.frag`. A face is
/// its texture (layer `layer` of the brush texture array) times its colour
/// (white for a textured brush; an untextured one is its colour on the
/// white layer); lit as Python lights it: `(0.1 + ambient) * base` plus, for
/// each point light in range, `diff * colour * intensity * (1 - d / r)^2 *
/// base`; then distance fog. Texels under 0.1 alpha are discarded.
///
/// Face bits: `FACE_NODRAW` faces are dropped when `cam.w` is set (Play, or
/// Filter > Nodraw off), their vertices all landing on one point so they
/// rasterise nothing and the mesh never changes; `FACE_UNLIT` (the entity
/// markers) is the colour as it is.
const SHADER: &str = r#"
// vp: of places from the eye (`clip_of`).
struct U { vp: mat4x4<f32>, cam: vec4<f32>, fog: vec4<f32>, fog_col: vec4<f32>, ambient: vec4<f32>,
           grid0: vec4<f32>, grid1: vec4<f32>,
           // Advanced: x base exposure, y 1 / it, z what a reflection finds
           // indoors, w default roughness; then the fog in scene light
           // (linear) and the default metalness.
           hd: vec4<f32>, hd_fog: vec4<f32>,
           // The camera's right (w: the view distance, past which nothing is
           // drawn) and up (billboards).
           // up.w: 1 while nothing is drawn with its texture (Solid Lit).
           right: vec4<f32>, up: vec4<f32>,
           // Advanced's environment (hd_env.rs): the sky's light on an
           // upward, a sideways and a downward surface (w: the sky light
           // volume off 0, on 1, a window following the view 2; the haze's
           // density; its height falloff), the volume's corner (w: the
           // normal offset) and 1 / its extent (w: the environment map's
           // top mip), what a reflection finds under the horizon (w: 1
           // without a reflection pass) and where no sky light reaches.
           sky_up: vec4<f32>, sky_side: vec4<f32>, sky_down: vec4<f32>,
           sky_origin: vec4<f32>, sky_scale: vec4<f32>,
           refl_fallback: vec4<f32>, refl_indoor: vec4<f32>,
           // The sun: toward it (w: 1 when it shines), its radiance (w:
           // its shadow's strength), world to its shadow map's clip
           // space, and 1 / the map's size, its size, the normal offset.
           sun_dir: vec4<f32>, sun_col: vec4<f32>, sun_m: mat4x4<f32>, sun_params: vec4<f32>,
           // The clouds (passes/atmosphere.rs `CLOUD_WGSL`): cover (0:
           // none), softness, height, 1 / size; how far they have drifted,
           // how dark their shadows are (0: none).
           cloud: vec4<f32>, cloud_off: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(1) @binding(0) var tex64: texture_2d_array<f32>;
@group(1) @binding(1) var tex128: texture_2d_array<f32>;
@group(1) @binding(2) var tex256: texture_2d_array<f32>;
@group(1) @binding(3) var tex512: texture_2d_array<f32>;
@group(1) @binding(4) var tex1024: texture_2d_array<f32>;
@group(1) @binding(5) var tex2048: texture_2d_array<f32>;
@group(1) @binding(8) var samp: sampler;
// Texture id -> the layer drawn for it (`texture_id(bucket, layer)`): the
// white layer until the texture's pixels are uploaded (textures.rs `map`);
// and how far it has scrolled (`Textures::scrolled`). A texture, not a
// buffer: a card may bind no more than four of those at once (card.rs).
@group(1) @binding(9) var tex_map: texture_2d<u32>;
fn tex_row(id: u32) -> vec4<u32> { return textureLoad(tex_map, vec2<u32>(id & 255u, id >> 8u), 0); }
fn tex_slot(id: u32) -> u32 { return tex_row(id).x; }
fn tex_scroll(id: u32) -> vec2<f32> { return bitcast<vec2<f32>>(tex_row(id).yz); }
// Six rows a light (`gpu_light_row`): the four of `scene::LightRow`, then
// derived once when the lights change: the box's half size floored at 1
// and the radius squared; Advanced's radiance factor and whether it is
// constant (a volume's level is: it is lit from a point 0.001 away). A
// volume's fourth row starts with the cosine and sine its box is turned by.
struct Lights { l: array<vec4<f32>, LIGHT_ROWS_768> };
@group(2) @binding(0) var<uniform> lights: Lights;
// The light grid (`fio_app::lightgrid`): world-space cells, four words
// of light bits each, `[layer][z][x]`. `u.grid0` is its low corner and one
// over a cell's side, `u.grid1` one over a layer's height, the cells
// across and the layers.
@group(2) @binding(1) var<storage, read> cells: array<vec4<u32>>;
// Point-light shadows (passes/shadows.rs): every map in one depth array,
// six layers a shadow slot (layer slot * 6 + cube face), each map in the
// corner of its layers. `shadow.slot_of`: each packed light's slot, -1 for
// none, -2 for one that does not shine here (`is_stand_in`).
// `shadow.face[s]`: the face's width in texels, that over a layer's,
// the light's softness and bias (0: the default). `shadow.from[s]`: from
// where the light is to where it was when the slot's map was drawn.
// `shadow.edges.x`: 2 soft, 1 less soft, 0 hard (Settings > Advanced).
struct Shadow { slot_of: array<vec4<i32>, 128>, face: array<vec4<f32>, 9>, from_: array<vec4<f32>, 9>, edges: vec4<f32> };
@group(2) @binding(2) var<uniform> shadow: Shadow;
@group(2) @binding(3) var shadow_maps: texture_depth_2d_array;
@group(2) @binding(4) var shadow_cmp: sampler_comparison;
// The frame drawn so far, for the passes that read it (passes.rs): a copy
// of its colour, its depth (`textureLoad`), linear clamped sampling.
// 1x1 stand-ins until the view's pass is split.
@group(2) @binding(5) var frame_colour: texture_2d<f32>;
@group(2) @binding(6) var frame_depth: texture_depth_2d;
@group(2) @binding(7) var frame_samp: sampler;
// Linear, mipped, round about and held at the poles: the light cookies'
// (cookies.rs), and Advanced's environment map's.
@group(2) @binding(12) var env_samp: sampler;
//#advanced
// Advanced's environment (hd_env.rs): the sky light volume (r light, g
// open) and the environment map (equirectangular, linear).
@group(2) @binding(10) var sky_vol: texture_3d<f32>;
@group(2) @binding(16) var bounce_vol: texture_3d<f32>;
@group(2) @binding(11) var env_map: texture_2d<f32>;
// The clouds' noise (`fio_app::clouds::noise`), for their shadows.
@group(2) @binding(15) var cloud_tex: texture_2d<f32>;
fn cloud_texel(uv: vec2<f32>, lod: f32) -> vec4<f32> { return textureSampleLevel(cloud_tex, samp, uv, lod); }
//#both
// Light cookies (cookies.rs): one octahedral image a layer, read through
// the environment's sampler (linear, mipped).
@group(2) @binding(14) var cookie_maps: texture_2d_array<f32>;
// fioOctahedral: a direction out of the light as the image's uv.
fn octahedral(d0: vec3<f32>) -> vec2<f32> {
    let d = d0 / (abs(d0.x) + abs(d0.y) + abs(d0.z));
    var p = d.xz;
    if (d.y > 0.0) {
        let s = vec2<f32>(select(-1.0, 1.0, p.x >= 0.0), select(-1.0, 1.0, p.y >= 0.0));
        p = (vec2<f32>(1.0) - abs(p.yx)) * s;
    }
    return p * 0.5 + vec2<f32>(0.5);
}
// ---- Water caustics (engine/water_caustics.py, fio_app::water_caustics) ----
// The fragment's face, towards the eye, and whether the fuller pattern is
// drawn (Advanced): set by `light_pixel`.
var<private> light_face: vec3<f32>;
var<private> light_fine: bool;
// Where on the pattern a sprite's fragment is, z 1 (0: by its place in the
// world): a picture that turns with the viewer would drag the world's
// pattern about, and smear it when seen along an axis.
var<private> light_across: vec3<f32>;
fn caustic_at(p: vec2<f32>) -> vec2<f32> { return select(p, light_across.xy, light_across.z > 0.5); }
// fioCookiePixel: a fragment's size at `wp`, taken before the light loop.
fn light_pixel(wp: vec3<f32>, fine: bool) -> f32 { return light_pixel_of(wp, dpdx(wp), dpdy(wp), fine); }
fn light_pixel_of(wp: vec3<f32>, px: vec3<f32>, py: vec3<f32>, fine: bool) -> f32 {
    let f = cross(px, py);
    light_face = select(-f, f, dot(f, u.cam.xyz - wp) >= 0.0);
    light_fine = fine;
    return max(length(px), length(py));
}
// A caustic light's row: xyz where it stands; half sizes x, z, y; minus its
// mode (1 up, 2 sideways, 3 both). Its water's top.
fn caustic_top(k: i32) -> f32 {
    let h = lights.l[6 * k + 2];
    let half_y = max(h.z, 1.0);
    return lights.l[6 * k].y + select(half_y, min(8.0, half_y), h.w > -1.5);
}
// fioCausticTile: a network of bright lines that drift and change, an
// iterated warp over one tile.
fn caustic_tile(uv: vec2<f32>, t: f32, steps: i32, divide: f32) -> f32 {
    let q = uv * 6.2831853;
    let p = q - floor(q / 6.2831853) * 6.2831853 - 250.0;
    var i = p;
    var c = 1.0;
    for (var n = 0; n < steps; n++) {
        let tt = t * (1.0 - (3.5 / f32(n + 1)));
        i = p + vec2<f32>(cos(tt - i.x) + sin(tt + i.y), sin(tt - i.y) + cos(tt + i.x));
        c += 1.0 / length(vec2<f32>(p.x * 0.005 / sin(i.x + tt), p.y * 0.005 / cos(i.y + tt)));
    }
    c = 1.17 - pow(c / divide, 1.4);
    return clamp(pow(abs(c), 8.0), 0.0, 1.0);
}
// fioCausticNet: two tiles of different sizes, one turned; Classic one, of
// half the warps (CAUSTIC_LOW_GLSL).
fn caustic_net(p: vec2<f32>, scale: f32, t: f32) -> f32 {
    if (!light_fine) { return caustic_tile(p / (300.0 * scale), t, 2, 3.0); }
    let q = vec2<f32>(p.x * 0.866 - p.y * 0.5, p.x * 0.5 + p.y * 0.866);
    return max(caustic_tile(p / (260.0 * scale), t, 4, 4.0),
               0.8 * caustic_tile(q / (410.0 * scale), t * 0.83 + 7.0, 4, 4.0));
}
// fioToLight for a caustic light: the nearest of the water the surface
// faces, a little inside, rather than one point under its middle.
fn caustic_from(k: i32, wp: vec3<f32>) -> vec3<f32> {
    let lp = lights.l[6 * k].xyz;
    let h = lights.l[6 * k + 2];
    let sideways = h.w < -1.5;
    let half_y = max(h.z, 1.0);
    let top = caustic_top(k);
    let inset = max(h.xy - 8.0, vec2<f32>(0.0));
    let len = length(light_face);
    if (h.w != -2.0 && wp.y >= top) {
        let face = select(vec3<f32>(0.0, -1.0, 0.0), light_face / len, len > 0.0);
        let at = clamp(wp.xz + face.xz * (wp.y - top), lp.xz - inset, lp.xz + inset);
        return vec3<f32>(at.x, top - min(16.0, half_y), at.y) - wp;
    }
    if (sideways) {
        let inset_y = max(half_y - 8.0, 0.0);
        let middle = top - half_y;
        let half = vec3<f32>(inset.x, inset_y, inset.y);
        let centre = vec3<f32>(lp.x, middle, lp.z);
        let at = clamp(wp, centre - half, centre + half);
        if (len > 0.0 && abs(light_face.y) > 0.7 * len) {
            // A floor or ceiling beside the water, level with some of it:
            // the light falls across it from the water's edge.
            let edge = select(middle - inset_y, middle + inset_y, light_face.y > 0.0);
            let slant = vec3<f32>(at.x, edge, at.z) - wp;
            if (slant.y * light_face.y > 0.0) {
                return normalize(slant) * max(length(at - wp), 1.0);
            }
        }
        return at - wp;
    }
    return lp - wp;
}
// fioCaustic: how bright light `k`'s pattern is at `wp`.
fn caustic_tint(k: i32, wp: vec3<f32>) -> vec3<f32> {
    let lp = lights.l[6 * k].xyz;
    let h = lights.l[6 * k + 2];
    let top = caustic_top(k);
    let bottom = top - 2.0 * max(h.z, 1.0);
    let reach = max(lights.l[6 * k + 1].w - length(h.xy), 16.0);
    let t = u.fog_col.w * 0.6;
    let outside = max(abs(wp.xz - lp.xz) - h.xy, vec2<f32>(0.0));
    let off = length(outside);
    let len = max(length(light_face), 1.0e-6);
    var light = 0.0;
    if (h.w != -2.0) {
        // Up: over the footprint, above the surface and on the bed.
        let above = abs(wp.y - top);
        let mask = (1.0 - smoothstep(0.0, 24.0 + above * 0.35, off)) * (1.0 - smoothstep(reach * 0.5, reach, above));
        if (mask > 0.0) { light = mask * caustic_net(caustic_at(wp.xz), 1.0 + above * 0.0015, t); }
    }
    if (h.w < -1.5 && off > 0.0) {
        // Sideways: beside the sides, about the water's own height, in the
        // plane of the surface it falls on.
        let vertical = max(max(wp.y - top, bottom - wp.y), 0.0);
        let mask = (1.0 - smoothstep(reach * 0.5, reach, off)) * (1.0 - smoothstep(0.0, 24.0 + off * 0.35, vertical));
        if (mask > 0.0) {
            var wall = select(wp.xy, wp.zy, outside.x > outside.y);
            if (abs(light_face.y) / len > 0.7) { wall = wp.xz; }
            light = max(light, mask * caustic_net(caustic_at(wall), 1.0 + off * 0.0015, t));
        }
    }
    if (light > 0.0) {
        // Lit at least about as well as 0.6 of a face straight at the water.
        let to = caustic_from(k, wp);
        let facing = dot(light_face / len, to / max(length(to), 1.0e-6));
        if (facing > 0.05) { light *= clamp(0.6 / facing, 1.0, 3.0); }
    }
    return vec3<f32>(light * 2.5);
}
// ---- What a portal gives (fio_app::portal_lights) ----
// Its row: where it shines from; the aperture's centre and code (-10 on: the
// light that comes through it, -12 on: its rim's); its right half, minus its
// half height; its normal (`gpu_light_row`).
fn portal_light(k: i32) -> bool { return lights.l[6 * k + 2].w < -5.0; }
// Where `p` is over the aperture, from its middle, right and up.
fn portal_across(k: i32, p: vec3<f32>) -> vec2<f32> {
    let half = lights.l[6 * k + 3].xyz;
    let right = half / length(half);
    let q = p - lights.l[6 * k + 2].xyz;
    return vec2<f32>(dot(q, right), dot(q, cross(lights.l[6 * k + 4].xyz, right)));
}
// From `wp` to where it sees the light: the rim's glow comes from the part of
// the aperture nearest, a little before it.
fn portal_from(k: i32, wp: vec3<f32>) -> vec3<f32> {
    let at = lights.l[6 * k].xyz;
    let kind = lights.l[6 * k + 2].w;
    if (kind > -12.0 || kind <= -14.0) { return at - wp; }
    let half = lights.l[6 * k + 3];
    let wide = length(half.xyz);
    let most = vec2<f32>(wide, -half.w) * 0.6;
    let q = clamp(portal_across(k, wp), -most, most);
    let right = half.xyz / wide;
    return at + right * q.x + cross(lights.l[6 * k + 4].xyz, right) * q.y - wp;
}
// How much of it reaches `wp`: before the portal alone, and what comes
// through it as wide as the aperture lets it.
fn portal_lit(k: i32, wp: vec3<f32>) -> f32 {
    let c = lights.l[6 * k + 2];
    let n = lights.l[6 * k + 4].xyz;
    let before = dot(wp - c.xyz, n);
    if (c.w <= -12.0 && c.w > -14.0) { return smoothstep(-20.0, -4.0, before); }
    if (before <= 0.0) { return 0.0; }
    let at = lights.l[6 * k].xyz;
    let deep = dot(c.xyz - at, n);
    let q = abs(portal_across(k, at + (wp - at) * (deep / (deep + before))));
    let half = lights.l[6 * k + 3];
    let edge = min(length(half.xyz) - q.x, -half.w - q.y);
    return smoothstep(0.0, 3.0, edge);
}
// How dark door of light `k` leaves what stands at `wp` for `eye`: 1 where
// its light comes from straight behind (only the side turned away is lit), 0
// where it falls on the side seen, or does not reach.
fn before_door(k: i32, wp: vec3<f32>, eye: vec3<f32>) -> f32 {
    let c = lights.l[6 * k + 2];
    if (c.w > -14.0) { return 0.0; }
    let ray = wp - c.xyz;
    let far = length(ray);
    let reach = lights.l[6 * k + 1].w;
    if (far >= reach || dot(ray, lights.l[6 * k + 4].xyz) <= 0.0) { return 0.0; }
    let along = dot(ray.xz, normalize(eye.xz - wp.xz)) / max(length(ray.xz), 1e-3);
    return smoothstep(0.1, 0.75, along) * (1.0 - smoothstep(0.55, 1.0, far / reach));
}
// fioToLight: from `wp` to where it sees light `k`.
fn light_from(k: i32, wp: vec3<f32>) -> vec3<f32> {
    if (lights.l[6 * k + 2].w < 0.0) {
        if (portal_light(k)) { return portal_from(k, wp); }
        return caustic_from(k, wp);
    }
    return lights.l[6 * k].xyz - wp;
}
// How far `wp` is from the middle of volume `k`'s box along each of its own
// sides (x across, y up, z deep): the box may be turned (`gpu_light_row`).
fn volume_off(k: i32, wp: vec3<f32>) -> vec3<f32> {
    let d = wp - lights.l[6 * k + 2].xyz;
    let turn = lights.l[6 * k + 3].xy;
    return abs(vec3<f32>(d.x * turn.x - d.z * turn.y, d.y, d.x * turn.y + d.z * turn.x));
}
// How much of light `k` a Spotlight's cone, or a portal, lets through to `wp`
// (all of it for any other light): `scene::spot_of` holds its way and its edge.
fn spot_lit(k: i32, wp: vec3<f32>) -> f32 {
    let code = lights.l[6 * k + 2].w;
    if (code <= 0.0 || code >= 1.0) {
        if (code < -5.0) { return portal_lit(k, wp); }
        return 1.0;
    }
    let edge = code * 4.0 - 2.0;
    let from_light = wp - lights.l[6 * k].xyz;
    let c = dot(from_light, lights.l[6 * k + 3].xyz) / max(length(from_light), 0.001);
    return smoothstep(edge, mix(edge, 1.0, 0.45), c);
}
// fioLightColor's cookie: the image light `k` projects at `wp` (white for a
// light without one), its mip by the fragment's size `px` (fioCookiePixel)
// and softened towards the light's radius (COOKIE_SOFTEN_LODS 3).
fn cookie_tint(k: i32, wp: vec3<f32>, px: f32) -> vec3<f32> {
    let code = lights.l[6 * k + 2].w;
    if (code < 1.0) {
        if (code < 0.0 && code > -5.0) { return caustic_tint(k, wp); }
        return vec3<f32>(spot_lit(k, wp));
    }
    let from_light = wp - lights.l[6 * k].xyz;
    let dist = max(length(from_light), 0.001);
    let uv = octahedral(from_light / dist);
    let texel = dist * 3.5449 / f32(textureDimensions(cookie_maps).x);
    let lod = log2(max(px / texel, 1.0)) + 3.0 * clamp(dist / max(lights.l[6 * k + 1].w, 1.0), 0.0, 1.0);
    return textureSampleLevel(cookie_maps, env_samp, uv, i32(floor(code)) - 1, lod).rgb;
}
// fioSourceFade: a light whose source has a size (a tube, a screen) fades in
// over it, `to` the fragment's offset to the light.
fn source_fade(k: i32, to: vec3<f32>) -> f32 {
    let size = lights.l[6 * k + 5].w;
    if (size <= 0.0) { return 1.0; }
    return smoothstep(0.0, size, length(to));
}
// fioCookieShadow: a cookie light's own shadow leaves `floor` of it lit.
fn cookie_lit(k: i32, lit: f32) -> f32 {
    let code = lights.l[6 * k + 2].w;
    if (code < 1.0) { return lit; }
    return max(lit, fract(code) * 2.0);
}
fn shadow_slot(k: i32) -> i32 { return shadow.slot_of[k >> 2u][k & 3]; }
// Light `k` stands in for the sun, and this view has Advanced's own.
fn is_stand_in(k: i32) -> bool { return shadow_slot(k) < -1; }
// `_shadowFilter`: (softness, bias), 0 standing for the defaults.
fn shadow_filter(s: i32) -> vec2<f32> {
    let f = shadow.face[s];
    return vec2<f32>(select(1.25, f.z, f.z > 0.0), select(1.0, f.w, f.w > 0.0));
}
// Where a cube lookup of `d` lands: (s, t) on its face, and the face
// (+X, -X, +Y, -Y, +Z, -Z), by the GL cube map's table; ties go to x, then y.
fn shadow_cube(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d);
    var uv: vec2<f32>;
    var ma: f32;
    var face: f32;
    if (a.x >= a.y && a.x >= a.z) {
        ma = a.x; face = select(1.0, 0.0, d.x > 0.0);
        uv = vec2<f32>(select(d.z, -d.z, d.x > 0.0), -d.y);
    } else if (a.y >= a.z) {
        ma = a.y; face = select(3.0, 2.0, d.y > 0.0);
        uv = vec2<f32>(d.x, select(-d.z, d.z, d.y > 0.0));
    } else {
        ma = a.z; face = select(5.0, 4.0, d.z > 0.0);
        uv = vec2<f32>(select(-d.x, d.x, d.z > 0.0), -d.y);
    }
    return vec3<f32>(uv / max(ma, 1e-9) * 0.5 + 0.5, face);
}
// The disk's taps (`calcPointShadow`'s sampleDirs).
var<private> SHADOW_DIRS: array<vec3<f32>, 20> = array<vec3<f32>, 20>(
    vec3<f32>( 1.0, 1.0, 1.0), vec3<f32>( 1.0,-1.0, 1.0), vec3<f32>(-1.0,-1.0, 1.0), vec3<f32>(-1.0, 1.0, 1.0),
    vec3<f32>( 1.0, 1.0,-1.0), vec3<f32>( 1.0,-1.0,-1.0), vec3<f32>(-1.0,-1.0,-1.0), vec3<f32>(-1.0, 1.0,-1.0),
    vec3<f32>( 1.0, 1.0, 0.0), vec3<f32>( 1.0,-1.0, 0.0), vec3<f32>(-1.0,-1.0, 0.0), vec3<f32>(-1.0, 1.0, 0.0),
    vec3<f32>( 1.0, 0.0, 1.0), vec3<f32>(-1.0, 0.0, 1.0), vec3<f32>( 1.0, 0.0,-1.0), vec3<f32>(-1.0, 0.0,-1.0),
    vec3<f32>( 0.0, 1.0, 1.0), vec3<f32>( 0.0,-1.0, 1.0), vec3<f32>( 0.0,-1.0,-1.0), vec3<f32>( 0.0, 1.0,-1.0));
// The texel size, filter disk and bias of a lookup at `current` from the
// light (`calcPointShadow`): x the disk's radius, y the bias, z a texel.
fn shadow_spread(s: i32, current: f32, ndotl: f32) -> vec3<f32> {
    let texel = current * 2.0 / max(shadow.face[s].x, 1.0);
    let f = shadow_filter(s);
    let disk = texel * f.x;
    let slope = clamp(sqrt(max(1.0 - ndotl * ndotl, 0.0)) / max(ndotl, 0.1), 0.0, 10.0);
    return vec3<f32>(disk, (disk + (texel + disk) * (1.0 + slope)) * f.y, texel);
}
// Classic (`shaders.SHADOW_GLSL`): 0 lit .. 1 shadowed, twenty nearest
// taps of the cube over the disk. `to_it`: the light less the fragment.
fn point_shadow(s: i32, to_it: vec3<f32>, far: f32, ndotl: f32) -> f32 {
    let to_light = to_it + shadow.from_[s].xyz;
    let current = length(to_light);
    if (current >= far) { return 0.0; }
    let look = -to_light;
    let spread = shadow_spread(s, current, ndotl);
    let width = shadow.face[s].x;
    let last = i32(width) - 1;
    var hits = 0.0;
    if (shadow.edges.x < 2.0) {
        // Four of the taps, round about, or the middle alone.
        let taps = select(1, 4, shadow.edges.x > 0.0);
        var some = array<i32, 4>(0, 2, 5, 7);
        for (var k = 0; k < taps; k++) {
            let c = shadow_cube(look + SHADOW_DIRS[some[k]] * select(0.0, spread.x, taps > 1));
            let p = clamp(vec2<i32>(floor(c.xy * width)), vec2<i32>(0), vec2<i32>(last));
            if (current - spread.y > textureLoad(shadow_maps, p, s * 6 + i32(c.z), 0) * far) { hits += 1.0; }
        }
        return hits / f32(taps);
    }
    // The eight furthest of the twenty first: the corners of the disk's cube,
    // which every other tap lies between. Where they agree, all in the light
    // or all in the shadow, the other twelve are not read: nearly every
    // pixel (Rust only; `edges.y`, `FIO_SHADOW_TAPS=all`: all twenty always).
    // Where they do not agree, all twenty, and the same sum.
    for (var k = 0; k < 8; k++) {
        let c = shadow_cube(look + SHADOW_DIRS[k] * spread.x);
        let p = clamp(vec2<i32>(floor(c.xy * width)), vec2<i32>(0), vec2<i32>(last));
        let closest = textureLoad(shadow_maps, p, s * 6 + i32(c.z), 0) * far;
        if (current - spread.y > closest) { hits += 1.0; }
    }
    if (shadow.edges.y < 0.5 && (hits == 0.0 || hits == 8.0)) { return hits * 0.125; }
    for (var k = 8; k < 20; k++) {
        let c = shadow_cube(look + SHADOW_DIRS[k] * spread.x);
        let p = clamp(vec2<i32>(floor(c.xy * width)), vec2<i32>(0), vec2<i32>(last));
        let closest = textureLoad(shadow_maps, p, s * 6 + i32(c.z), 0) * far;
        if (current - spread.y > closest) { hits += 1.0; }
    }
    return hits / 20.0;
}
// Advanced (`hd_high/lighting.POINT_SHADOW_GLSL`): the same disk and bias
// in nine bilinear comparisons, kept on the lookup's face.
fn point_shadow_hd(s: i32, to_it: vec3<f32>, far: f32, ndotl: f32) -> f32 {
    let to_light = to_it + shadow.from_[s].xyz;
    let current = length(to_light);
    if (current >= far) { return 0.0; }
    let spread = shadow_spread(s, current, ndotl);
    let reference = (current - spread.y) / far;
    let c = shadow_cube(-to_light);
    let f = shadow.face[s];
    let width = max(f.x, 1.0);
    let at = c.xy * width;
    let to_layer = f.y / width;
    let layer = s * 6 + i32(c.z);
    let r = shadow_filter(s).x;
    var lit = 0.0;
    if (shadow.edges.x < 2.0) {
        let wide = shadow.edges.x > 0.0;
        for (var k = 0; k < select(1, 4, wide); k++) {
            let o = select(vec2<f32>(0.0), vec2<f32>(f32(k & 1), f32(k >> 1u)) - 0.5, wide);
            let tap = clamp(at + o * r, vec2<f32>(0.5), vec2<f32>(width - 0.5)) * to_layer;
            lit += textureSampleCompareLevel(shadow_maps, shadow_cmp, tap, layer, reference);
        }
        return 1.0 - lit / select(1.0, 4.0, wide);
    }
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let tap = clamp(at + vec2<f32>(f32(x), f32(y)) * r, vec2<f32>(0.5), vec2<f32>(width - 0.5)) * to_layer;
            lit += textureSampleCompareLevel(shadow_maps, shadow_cmp, tap, layer, reference);
        }
    }
    return 1.0 - lit / 9.0;
}
struct VO {
    @builtin(position) pos: vec4<f32>,
    @location(0) n: vec3<f32>,
    @location(1) c: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) tex_id: u32,
    @location(4) @interpolate(flat) unlit: u32,
    @location(5) wp: vec3<f32>,
    // Advanced only (vs_hd): the texture's material row and the face's
    // axes of u and v (hd_material_gpu.rs).
    @location(6) @interpolate(flat) mat: vec4<f32>,
    @location(7) @interpolate(flat) tu: vec3<f32>,
    @location(8) @interpolate(flat) tv: vec3<f32>,
};
// A corner: where it was authored, its UV and its face's row (mesh_table.rs).
@vertex fn vs(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) face: u32) -> VO {
    return vs_common(placed(p, face), uv);
}
//#advanced
// Advanced's: also the material row of the face's texture and its axes
// (six halves in three words, `hd_material::pack_axes`).
@vertex fn vs_hd(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) face: u32) -> VO {
    let at = placed(p, face);
    let axes = at.axes;
    var o = vs_common(at, uv);
    o.mat = mat_row(at.layer);
    o.tu = vec3<f32>(half(axes.x), half(axes.x >> 16u), half(axes.y));
    o.tv = vec3<f32>(half(axes.y >> 16u), half(axes.z), half(axes.z >> 16u));
    return o;
}
// The IEEE half in the low 16 bits of `h` (unpack2x16float needs a
// capability not every adapter has).
fn half(h: u32) -> f32 {
    let e = i32((h >> 10u) & 31u);
    let m = f32(h & 1023u);
    let v = select(ldexp(1.0 + m / 1024.0, e - 15), ldexp(m, -24), e == 0);
    return select(v, -v, (h & 0x8000u) != 0u);
}
//#both
// Where the world's `p` lands. Worked out from the eye: far from the
// origin, `vp * p` would round z and w apart by more than what separates
// two surfaces there (Python's `projection * view * p` keeps them together).
fn clip_of(p: vec3<f32>) -> vec4<f32> { return u.vp * vec4<f32>(p - u.cam.xyz, 1.0); }
fn vs_common(at: Placed, uv: vec2<f32>) -> VO {
    var o: VO;
    o.pos = clip_of(at.p); o.n = at.n; o.c = at.c; o.wp = at.p;
    o.uv = uv + tex_scroll(at.layer);
    o.tex_id = tex_slot(at.layer);
    // 2: neon (FACE_NEON), lit by no lamp.
    o.unlit = select(select(0u, 1u, at.bits == 2u || at.bits == 3u), 2u, at.bits == 5u);
    // 3: a cable's flags, 4: a cable, while editing (FACE_FLAGS, FACE_CABLE).
    if (at.bits >= 6u && u.ambient.w < 0.5) { o.unlit = at.bits - 3u; }
    // Hidden; a nodraw face (FACE_NODRAW) where those are not drawn; an
    // editor-only marker (FACE_EDITOR_MARKER) while playing (ambient.w).
    if (!at.shown || (at.bits == 1u && u.cam.w > 0.5) || (at.bits == 3u && u.ambient.w > 0.5)) {
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}
// A grid cell's lights: a bit for each the shader takes, 128 to a row of
// `cells`. Four rows a cell (512 lights) where the card binds as many in one
// uniform buffer, else one (`gfx::light_rows`).
alias Cell = array<vec4<u32>, LIGHT_ROWS_N>;
const LIGHT_ROWS: u32 = LIGHT_ROWS_N;
const LIGHT_WORDS: u32 = 4u * LIGHT_ROWS;
// The light bits of the grid cell holding `wp`.
fn cell_bits(wp: vec3<f32>) -> Cell {
    let n = i32(u.grid1.y);
    let g = floor((wp - u.grid0.xyz) * vec3<f32>(u.grid0.w, u.grid1.x, u.grid0.w));
    let gx = clamp(i32(g.x), 0, n - 1);
    let gy = clamp(i32(g.y), 0, i32(u.grid1.z) - 1);
    let gz = clamp(i32(g.z), 0, n - 1);
    let at = LIGHT_ROWS_N * ((gy * n + gz) * n + gx);
    var c: Cell;
    for (var k = 0; k < LIGHT_ROWS_N; k++) { c[k] = cells[at + k]; }
    return c;
}
// What is seen of a cable (`unlit` 3 and 4) while editing: its own colour,
// that of a dark one raised to a light grey.
fn cable_shown(i: VO, base: vec3<f32>) -> vec3<f32> {
    if (i.unlit == 3u) { return base; }
    let light = base + max(0.0, 0.75 - max(base.r, max(base.g, base.b)));
    return light * (0.85 + 0.15 * normalize(i.n).y);
}
@fragment fn fs(i: VO) -> @location(0) vec4<f32> { return shade_classic(i); }
// The Overlay display's lines over the brushes' own triangles.
@vertex fn lines_vs(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) face: u32) -> VO {
    var o = vs_common(placed(p, face), uv);
    if (o.unlit == 1u) { o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0); }
    return o;
}
@fragment fn lines_fs(i: VO) -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
@fragment fn lines_fs_hd(i: VO) -> @location(0) vec4<f32> { return vec4<f32>(display_to_scene(vec3<f32>(1.0)), -1.0); }
// The Wireframe display's colour of a point (`wireframe/distance.py`):
// red and orange up close, through yellow, green and cyan to blue.
fn wire_colour(wp: vec3<f32>) -> vec3<f32> {
    let ramp = array<vec3<f32>, 6>(vec3<f32>(1.0, 0.12, 0.04), vec3<f32>(1.0, 0.45, 0.05), vec3<f32>(1.0, 0.85, 0.10),
                                   vec3<f32>(0.30, 1.0, 0.20), vec3<f32>(0.10, 0.85, 0.90), vec3<f32>(0.12, 0.25, 1.0));
    let t = length(wp - u.cam.xyz) / 1500.0;
    let x = clamp(t, 0.0, 1.0) * 5.0;
    let k = min(u32(x), 4u);
    return mix(ramp[k], ramp[k + 1u], x - f32(k)) * (1.0 - 0.75 * smoothstep(0.85, 1.6, t));
}
// (A pixel left out ends there and then: an Apple M5 draws it all the same
// where the walk over the lights comes after a `discard`.)
fn shade_classic(i: VO) -> vec4<f32> {
    // The texture id: its size class (bucket) and layer. Gradients are
    // taken here, in uniform control flow, for the per-bucket samples.
    let dx = fit_grad(i.tex_id, dpdx(i.uv));
    let dy = fit_grad(i.tex_id, dpdy(i.uv));
    // The lights to walk, taken here too, while every lane is running:
    // with subgroups the cells of the lanes that run together, merged
    // (CELLS_OF), so each light is read once for all of them and the walk
    // never diverges. A light outside a fragment's own cell adds exactly
    // nothing to it (lightgrid.rs), and the order stays lowest first, so
    // the sum is the same either way.
    var cell = cell_bits(i.wp);
    for (var k = 0u; k < LIGHT_ROWS; k++) { cell[k] = CELLS_OF(cell[k]); }
    if (i.unlit == 2u) { cell = Cell(); }
    let cookie_px = light_pixel(i.wp, false);
    let l = i32(i.tex_id & 0xffffu);
    var t: vec4<f32>;
    switch ((i.tex_id >> 16u) & 0xffu) {
        case 0u: { t = textureSampleGrad(tex64, samp, i.uv, l, dx, dy); }
        case 1u: { t = textureSampleGrad(tex128, samp, i.uv, l, dx, dy); }
        case 2u: { t = textureSampleGrad(tex256, samp, i.uv, l, dx, dy); }
        case 3u: { t = textureSampleGrad(tex512, samp, i.uv, l, dx, dy); }
        case 4u: { t = textureSampleGrad(tex1024, samp, i.uv, l, dx, dy); }
        default: { t = textureSampleGrad(tex2048, samp, i.uv, l, dx, dy); }
    }
    if (beyond(i.wp)) { discard; return vec4<f32>(0.0); }
    if (i.unlit == 1u) { return vec4<f32>(i.c, 1.0); }
    if (t.a < 0.1) { discard; return vec4<f32>(0.0); }
    let base = t.rgb * i.c;
    if (i.unlit >= 3u) { return vec4<f32>(cable_shown(i, base), 1.0); }
    let norm = normalize(i.n);
    var r = (vec3<f32>(0.1) + u.ambient.xyz) * base;
    if (i.unlit != 2u) { r += classic_sun(i.wp, norm) * base; }
    // This fragment's cell (above): only its lights are walked, lowest
    // first, so the sum is the full loop's with its zero terms left out.
    for (var word = 0u; word < LIGHT_WORDS; word++) {
      var bits = cell[word >> 2u][word & 3u];
      while (bits != 0u) {
        let k = i32(word * 32u + firstTrailingBit(bits));
        bits = bits & (bits - 1u);
        if (sun_instead(k)) { continue; }
        let a = lights.l[6 * k];
        let b = lights.l[6 * k + 1];
        let shape = lights.l[6 * k + 3];
        let fit = lights.l[6 * k + 4];
        var to = light_from(k, i.wp);
        var colour = b.rgb * cookie_tint(k, i.wp, cookie_px) * source_fade(k, to);
        if (shape.w > 0.0) {
            // A light volume (fioToLight, fioVolumeFalloff): lit from its
            // source with no fall-off, as bright as the fragment's place
            // in its box makes it (VOLUME_EDGE 16 past its faces). Its
            // place first: where it is dark the light adds nothing.
            let off = volume_off(k, i.wp);
            let past = clamp((off - fit.xyz) / 16.0, vec3<f32>(0.0), vec3<f32>(1.0));
            let inside = 1.0 - past * past * (3.0 - 2.0 * past);
            var fall = inside.x * inside.y * inside.z;
            if (fall <= 0.0) { continue; }
            if (shape.w < 1.5) {
                let p = min(off / fit.xyz, vec3<f32>(1.0));
                let left = clamp(1.0 - dot(p, p) / 3.0, 0.0, 1.0);
                fall = fall * left * left;
            }
            colour = colour * fall;
            let sd = length(to);
            to = select(vec3<f32>(0.0, 0.001, 0.0), to * (0.001 / sd), sd > 0.0);
        }
        let d2 = dot(to, to);
        if (d2 < fit.w) {
            let d = sqrt(d2);
            let diff = max(dot(norm, to / max(d, 1e-6)), 0.0);
            var att = 1.0 - d / b.w;
            att = att * att;
            // Its shadow, looked up from where the light is (a volume's
            // source at its true distance: fioShadowVector).
            var lit = 1.0;
            let si = shadow_slot(k);
            // (A lamp that sends this place no light, as beside a spot's cone, adds
            // nothing whatever its shadow says: the shadow is not looked up.)
            if (si >= 0 && diff > 0.0 && (shadow.edges.z > 0.5 || any(colour != vec3<f32>(0.0)))) { lit = cookie_lit(k, 1.0 - point_shadow(si, a.xyz - i.wp, b.w, diff)); }
            r += lit * diff * colour * a.w * att * base;
        }
      }
    }
    return vec4<f32>(mix(r, u.fog_col.rgb, fog_amount(i.wp)), t.a);
}
// ---- Advanced (engine/renderer/hd_high/surface.py, hdr.py) ----
// The physically shaded frame: written gamma-encoded and unclamped into a
// floating-point target, tone-mapped by the compose pass (POST_SHADER).
const POINT_LIGHT_GAIN: f32 = 3.0;
const EMISSIVE_GAIN: f32 = 5.0;
const PI: f32 = 3.14159265358979;
fn to_lin(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)); }
// hdr.fioDisplayToScene: a display colour (a classic program's: the entity
// markers) as the gamma-encoded scene value the tone curve brings back.
fn display_to_scene(c: vec3<f32>) -> vec3<f32> {
    let w2 = 16.0;
    let f = min(pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)), vec3<f32>(0.97));
    let b = vec3<f32>(1.0) - f;
    let x = (-b + sqrt(b * b + 4.0 * f / w2)) * (w2 * 0.5);
    return max(x, vec3<f32>(0.0)) * u.hd.y;
}
//#advanced
// fioLight: diffuse plus GGX specular for one light, times N.L.
// The terms that depend only on the fragment (`Surf`) are taken once,
// outside the light loop: `a2`, N.V and its visibility root.
struct Surf { n: vec3<f32>, v: vec3<f32>, diffuse: vec3<f32>, f0: vec3<f32>, a2: f32, nov: f32, gv: f32 };
fn surf(n: vec3<f32>, v: vec3<f32>, diffuse: vec3<f32>, f0: vec3<f32>, rough: f32) -> Surf {
    let a = max(rough * rough, 0.003);
    let a2 = a * a;
    let nov = max(dot(n, v), 1e-3);
    return Surf(n, v, diffuse, f0, a2, nov, sqrt(nov * nov * (1.0 - a2) + a2));
}
fn fio_light(s: Surf, l: vec3<f32>, radiance: vec3<f32>) -> vec3<f32> {
    let nol = max(dot(s.n, l), 0.0);
    if (nol <= 0.0) { return vec3<f32>(0.0); }
    let h = normalize(s.v + l);
    let noh = max(dot(s.n, h), 0.0);
    let voh = max(dot(s.v, h), 0.0);
    let dd = noh * noh * (s.a2 - 1.0) + 1.0;
    let ndf = s.a2 / (PI * dd * dd);
    let vis = 0.5 / (nol * s.gv + s.nov * sqrt(nol * nol * (1.0 - s.a2) + s.a2) + 1e-5);
    let m = 1.0 - voh;
    let m2 = m * m;
    let fres = s.f0 + (vec3<f32>(1.0) - s.f0) * (m2 * m2 * m);
    let spec = min(ndf * vis * PI, 60.0) * fres;
    return (s.diffuse * (vec3<f32>(1.0) - fres) + spec) * radiance * nol;
}
// fioEnvBRDF: split-sum environment BRDF (Karis' mobile approximation).
fn env_brdf(f0: vec3<f32>, rough: f32, nov: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = rough * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * nov)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + vec3<f32>(ab.y);
}
// fioEnvUV: equirectangular lookup.
fn env_dir_uv(d: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(atan2(d.x, -d.z) / (2.0 * PI) + 0.5, 0.5 - asin(clamp(d.y, -1.0, 1.0)) / PI);
}
// The light the surfaces about give back (the console's `radiosity`,
// radiosity.rs) where `sky_visible` last looked, in `bounce_vol`: six blocks
// of cells along z, what falls on a surface facing each way. A brush's flat
// side is one read, a slanted one two or three.
var<private> sky_bounce: vec3<f32> = vec3<f32>(0.0);
fn bounced(q: vec3<f32>, ng: vec3<f32>) -> vec3<f32> {
    let size = vec3<f32>(textureDimensions(bounce_vol)) * vec3<f32>(1.0, 1.0, 1.0 / 6.0);
    let c = q * vec3<f32>(textureDimensions(sky_vol)) * 0.5;
    let z = clamp(c.z, 0.5, size.z - 0.5);
    var sum = vec4<f32>(0.0);
    for (var a = 0; a < 3; a++) {
        let w = ng[a] * ng[a];
        if (w < 0.02) { continue; }
        let side = f32(a * 2) + select(0.0, 1.0, ng[a] > 0.0);
        let at = vec3<f32>(c.xy / size.xy, (side + z / size.z) / 6.0);
        sum += vec4<f32>(textureSampleLevel(bounce_vol, frame_samp, at, 0.0).rgb, 1.0) * w;
    }
    return sum.rgb / sum.w * u.sky_up.rgb;
}
// fioSkyVisible: how much of the sky's light reaches a point (skylight.rs):
// the point moved off its surface into the room it faces; the filtered
// light over the filtered share of open cells.
fn sky_visible(pos: vec3<f32>, ng: vec3<f32>) -> f32 {
    if (u.sky_up.w <= 0.0) { return 1.0; }
    let q = (pos + ng * u.sky_origin.w - u.sky_origin.xyz) * u.sky_scale.xyz;
    if (q.x <= 0.0 || q.x >= 1.0 || q.z <= 0.0 || q.z >= 1.0 || q.y >= 1.0) { return 1.0; }
    let s = textureSampleLevel(sky_vol, frame_samp, q, 0.0).rg;
    var open = clamp(s.r / max(s.g, 1e-4), 0.0, 1.0) * smoothstep(0.02, 0.2, s.g);
    if (u.sky_up.w > 4.5) { sky_bounce = bounced(q, ng); }
    if (u.sky_up.w == 2.0 || u.sky_up.w == 6.0) {
        let rim = min(q.xz, vec2<f32>(1.0) - q.xz);
        let inner = clamp(min(rim.x, rim.y) * 12.0, 0.0, 1.0);
        open = mix(1.0, open, inner);
        // (From wider in: its light comes from farther off.)
        sky_bounce *= clamp(min(rim.x, rim.y) * 6.0, 0.0, 1.0);
    }
    return open;
}
// fioShade's sun: behind the geometry's own horizon as well as the shadow
// map's, its light half under the occlusion.
fn sun_light(sf: Surf, pos: vec3<f32>, ng: vec3<f32>, occlusion: f32) -> vec3<f32> {
    let facing = dot(ng, u.sun_dir.xyz);
    if (facing <= 0.0 || u.sun_col.r + u.sun_col.g + u.sun_col.b <= 0.0) { return vec3<f32>(0.0); }
    var lit = smoothstep(0.0, 0.08, facing) * sun_shadow(pos, ng);
    if (lit <= 0.0) { return vec3<f32>(0.0); }
    // fioCloudShadow, only where the sun still reaches and under the clouds.
    if (u.cloud_off.z > 0.0 && pos.y < u.cloud.z) {
        let q = pos.xz + u.sun_dir.xz * ((u.cloud.z - pos.y) / max(u.sun_dir.y, 0.15));
        lit *= 1.0 - cloud_shade(q, u.cloud, u.cloud_off) * u.cloud_off.z;
    }
    return fio_light(sf, u.sun_dir.xyz, u.sun_col.rgb) * lit * mix(1.0, occlusion, 0.5);
}
// The sky's light on a surface facing `n`, by its elevation.
fn sky_light(n: vec3<f32>, open: f32) -> vec3<f32> {
    var c: vec3<f32>;
    if (n.y >= 0.0) { c = mix(u.sky_side.rgb, u.sky_up.rgb, n.y); } else { c = mix(u.sky_side.rgb, u.sky_down.rgb, -n.y); }
    return c * open + sky_bounce;
}
// What a surface too rough to show a picture reflects: the environment
// map's, hidden under the horizon where walls would be, and indoors what
// no sky light reaches (fioShade's environment term, without its BRDF).
fn env_seen(v: vec3<f32>, n: vec3<f32>, rough: f32, open: f32) -> vec3<f32> {
    let r = reflect(-v, n);
    let env = textureSampleLevel(env_map, env_samp, env_dir_uv(r), rough * u.sky_scale.w).rgb;
    // A reflection probe's: the whole room, nothing to hide.
    if (u.refl_indoor.w > 0.0) { return env * u.refl_indoor.w; }
    if (u.refl_fallback.w < 0.5) {
        let seen = mix(u.refl_fallback.rgb, env, smoothstep(-0.05, 0.45, r.y));
        return mix(u.refl_indoor.rgb, seen, open);
    }
    // No reflection pass: the sky's reflection, hidden near the horizon.
    return env * smoothstep(-0.1, 0.5, r.y) * open;
}
// Aerial perspective toward the sky at the horizon behind (`uAtmosphere`).
fn haze(c: vec3<f32>, wp: vec3<f32>, v: vec3<f32>, eye_dist: f32, open: f32) -> vec3<f32> {
    if (u.sky_side.w <= 0.0) { return c; }
    let density = u.sky_side.w * exp(-max(wp.y, 0.0) * u.sky_down.w);
    let h = (1.0 - exp(-eye_dist * density)) * open;
    // (With a probe in the map's place, the sky's light at the horizon.)
    var far = u.sky_side.rgb;
    if (u.refl_indoor.w <= 0.0) {
        far = textureSampleLevel(env_map, env_samp, env_dir_uv(normalize(vec3<f32>(-v.x, 0.04, -v.z))), max(u.sky_scale.w - 3.0, 0.0)).rgb;
    }
    return mix(c, far, h);
}
//#both
// Past the view distance: not drawn, whatever the far plane (flat, so
// farther away at the view's edges) would let through.
fn beyond(wp: vec3<f32>) -> bool {
    let d = wp - u.cam.xyz;
    return dot(d, d) > u.right.w * u.right.w;
}
fn fog_amount(wp: vec3<f32>) -> f32 { return fog_at(length(wp - u.cam.xyz)); }
fn fog_at(d: f32) -> f32 {
    var f = 0.0;
    if (u.fog.w > 0.5) {
        f = clamp((d - u.fog.x) / max(u.fog.y - u.fog.x, 1e-4), 0.0, 1.0);
        if (u.fog.z > 0.0) {
            let e = u.fog.z * max(d - u.fog.x, 0.0);
            f = max(f, clamp(1.0 - exp(-e * e), 0.0, 1.0));
        }
    }
    return f;
}
// The gradients of a texture's place, in its picture's own texels: the
// side its square layer stretches counts for less (`textures::stretch_bits`).
fn fit_grad(id: u32, g: vec2<f32>) -> vec2<f32> {
    let n = f32(i32(id) >> 24u) / 16.0;
    return g * vec2<f32>(exp2(min(n, 0.0)), exp2(min(-n, 0.0)));
}
fn texel(uv: vec2<f32>, tex_id: u32, ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let dx = fit_grad(tex_id, ddx);
    let dy = fit_grad(tex_id, ddy);
    let l = i32(tex_id & 0xffffu);
    var t: vec4<f32>;
    switch ((tex_id >> 16u) & 0xffu) {
        case 0u: { t = textureSampleGrad(tex64, samp, uv, l, dx, dy); }
        case 1u: { t = textureSampleGrad(tex128, samp, uv, l, dx, dy); }
        case 2u: { t = textureSampleGrad(tex256, samp, uv, l, dx, dy); }
        case 3u: { t = textureSampleGrad(tex512, samp, uv, l, dx, dy); }
        case 4u: { t = textureSampleGrad(tex1024, samp, uv, l, dx, dy); }
        default: { t = textureSampleGrad(tex2048, samp, uv, l, dx, dy); }
    }
    return t;
}
//#advanced
// The lit and textured programs' HD main, then fioShade, for a map with no
// sky (hd_sky none, the default without a sky image): the map's lamps and
// ambient, the environment's one colour for reflections, distance fog.
// The surfaces' data (surface.py `FragData`), the HD frame's second
// target, for the resolve pass (hd_post.rs): the shading normal (world,
// octahedral), how much sky light reaches the point (no sky light volume
// yet: all of it), the roughness; (0.5, 0.5, 1, 1) where nothing set it.
var<private> hd_data: vec4<f32> = vec4<f32>(0.5, 0.5, 1.0, 1.0);
struct HdOut { @location(0) colour: vec4<f32>, @location(1) data: vec4<f32> };
// fioPackNormal: a unit vector in two numbers (octahedral), 0..1 each.
fn pack_normal(v: vec3<f32>) -> vec2<f32> {
    let n = v / (abs(v.x) + abs(v.y) + abs(v.z));
    var o = n.xy;
    if (n.z < 0.0) {
        o = (vec2<f32>(1.0) - abs(n.yx)) * vec2<f32>(select(-1.0, 1.0, n.x >= 0.0), select(-1.0, 1.0, n.y >= 0.0));
    }
    return o * 0.5 + 0.5;
}
@fragment fn fs_hd(i: VO) -> HdOut {
    let c = shade_hd(i);
    return HdOut(c, hd_data);
}
fn shade_hd(i: VO) -> vec4<f32> {
    // The texture LOD bias (r_lodbias) as a scale on the gradients, for
    // the diffuse and its maps alike.
    let dx = dpdx(i.uv) * mat_params.p.y;
    let dy = dpdy(i.uv) * mat_params.p.y;
    var cell = cell_bits(i.wp);
    for (var k = 0u; k < LIGHT_ROWS; k++) { cell[k] = CELLS_OF(cell[k]); }
    if (i.unlit == 2u) { cell = Cell(); }
    let cookie_px = light_pixel(i.wp, true);
    let to_eye = u.cam.xyz - i.wp;
    var ng = normalize(i.n);
    if (dot(ng, to_eye) < 0.0) { ng = -ng; }
    // The material maps: parallax first, so the diffuse (and its alpha
    // test) is read where the maps are (hd_material_gpu.rs).
    let ms = hd_surface(i.uv, i.mat, i.tu, i.tv, ng, to_eye, dx, dy);
    let n = ms.n;
    let nx = dpdx(n);
    let ny = dpdy(n);
    let t = texel(ms.uv, i.tex_id, dx, dy);
    if (beyond(i.wp)) { discard; return vec4<f32>(0.0); }
    if (i.unlit == 1u) { return vec4<f32>(display_to_scene(i.c), 1.0); }
    if (t.a < 0.1) { discard; return vec4<f32>(0.0); }
    // An overbright colour is a light source (a glow brush, a neon tube).
    let base = t.rgb * i.c;
    if (i.unlit >= 3u) { return vec4<f32>(display_to_scene(cable_shown(i, base)), 1.0); }
    let over = max(base.r, max(base.g, base.b));
    let albedo = to_lin(base / max(over, 1.0));
    var emission = albedo * ms.glow;
    if (over > 1.0) { emission += albedo * (over - 1.0) * EMISSIVE_GAIN; }
    // fioShade.
    let eye_dist = length(to_eye);
    let v = to_eye / max(eye_dist, 1e-4);
    var rough = clamp(ms.rough, 0.04, 1.0);
    let spread = min(2.0 * 0.25 * (dot(nx, nx) + dot(ny, ny)), 0.36);
    rough = sqrt(clamp(rough * rough + spread, 0.0, 1.0));
    let metal = ms.metal;
    let occlusion = ms.occlusion;
    let f0 = mix(vec3<f32>(0.04), albedo, metal);
    let diffuse = albedo * (1.0 - metal);
    let nov = max(dot(n, v), 1e-3);
    // Sky light: three colours of the hemisphere, by the normal's
    // elevation, as much as reaches the point; the map's own ambient is
    // classic Fio's, a tenth plus what the map adds.
    let open = sky_visible(i.wp, ng);
    var result = diffuse * (sky_light(n, open) + to_lin(vec3<f32>(0.1) + u.ambient.xyz)) * occlusion;
    // Forward+: the lamps of this fragment's cell (fio_app::lightgrid),
    // merged across the subgroup as in `fs`.
    let sf = surf(n, v, diffuse, f0, rough);
    result += sun_light(sf, i.wp, ng, occlusion);
    for (var word = 0u; word < LIGHT_WORDS; word++) {
      var bits = cell[word >> 2u][word & 3u];
      while (bits != 0u) {
        let k = i32(word * 32u + firstTrailingBit(bits));
        bits = bits & (bits - 1u);
        if (is_stand_in(k)) { continue; }
        let a = lights.l[6 * k];
        let shape = lights.l[6 * k + 3];
        let fit = lights.l[6 * k + 4];
        let lin = lights.l[6 * k + 5];
        let to = light_from(k, i.wp);
        // Radiance: to_lin(colour * fade) * (level * att)^2.2 * GAIN, the
        // colour decoded and the gain folded in when the lights changed.
        var radiance: vec3<f32>;
        var l: vec3<f32>;
        if (shape.w > 0.0) {
            // A light volume: from its source without fall-off (its level
            // is constant, in `lin`), its fade taken to 1 / 2.2 first so
            // the decoded fade is the box fade itself
            // (shaders.VOLUME_LINEAR_GLSL).
            let off = volume_off(k, i.wp);
            let past = clamp((off - fit.xyz) / 16.0, vec3<f32>(0.0), vec3<f32>(1.0));
            let inside = 1.0 - past * past * (3.0 - 2.0 * past);
            var fade = inside.x * inside.y * inside.z;
            if (fade <= 0.0) { continue; }
            if (shape.w < 1.5) {
                let p = min(off / fit.xyz, vec3<f32>(1.0));
                let left = clamp(1.0 - dot(p, p) / 3.0, 0.0, 1.0);
                fade = fade * pow(left, 4.4);
            }
            let sd = length(to);
            l = select(vec3<f32>(0.0, 1.0, 0.0), to / sd, sd > 0.0);
            radiance = lin.rgb * fade * pow(source_fade(k, to), 2.2);
        } else {
            let d2 = dot(to, to);
            if (d2 >= fit.w) { continue; }
            let dist = sqrt(d2);
            l = to / dist;
            var att = 1.0 - dist / lights.l[6 * k + 1].w;
            att = att * att;
            // A lamp's level is a display quantity in classic Fio: decoded
            // like a colour.
            radiance = lin.rgb * pow(max(a.w * att * source_fade(k, to), 0.0), 2.2) * to_lin(cookie_tint(k, i.wp, cookie_px));
        }
        // (Nor does a lamp behind the face light the grooves of its material
        // that lean over to it: they would shine as lines on a dark wall.)
        let faces = dot(ng, l);
        if (dot(n, l) <= 0.0 || faces <= 0.0) { continue; }
        radiance *= smoothstep(0.0, 0.05, faces);
        // A lamp that sends this place no light, as beside a spot's cone,
        // adds nothing: neither its shadow nor its shine is worked out.
        if (shadow.edges.z < 0.5 && all(radiance == vec3<f32>(0.0))) { continue; }
        // The shadow lookup's slope bias goes by the face, not the
        // material's mapped normal.
        var lit = 1.0;
        let si = shadow_slot(k);
        if (si >= 0) { lit = cookie_lit(k, 1.0 - point_shadow_hd(si, to, lights.l[6 * k + 1].w, faces)); }
        result += lit * fio_light(sf, l, radiance);
      }
    }
    // Reflections: a surface too rough to show a picture takes the
    // environment's light here (indoors, one colour). A smoother one is
    // left to the reflection pass.
    let solid = t.a >= 0.999;
    let traced = u.refl_fallback.w < 0.5 && solid && rough < 0.5;
    if (u.refl_fallback.w < 0.5) {
        if (solid && !traced) {
            result += env_seen(v, n, rough, open) * env_brdf(f0, rough, nov) * mix(1.0, occlusion, 0.7);
        }
    } else {
        result += env_seen(v, n, rough, open) * env_brdf(f0, rough, nov) * occlusion;
    }
    result += emission;
    result = haze(result, i.wp, v, eye_dist, open);
    result = mix(result, u.hd_fog.rgb, fog_amount(i.wp));
    // Linear: Python writes encode(result) and its compose pass decodes it
    // again first; the float target keeps linear light as well, so both
    // pow calls are left out (the same picture, to rounding). Alpha below 1
    // asks the reflection pass for this pixel, and tells it the surface's
    // reflectance.
    hd_data = vec4<f32>(pack_normal(n), open, rough);
    let marker = clamp(max(f0.r, max(f0.g, f0.b)), 0.02, 0.95);
    return vec4<f32>(max(result, vec3<f32>(0.0)), select(1.0, marker, traced));
}
"#;

/// Classic's sky-cycle grade (`engine/classic_tint_gl.py`): one
/// full-screen triangle whose colour multiplies what is there. The colour
/// is the pass's blend constant (blend `0 * src + constant * dst`, Python's
/// `DST_COLOR, ZERO` with the tint as the source), so it needs no uniform.
const TINT_SHADER: &str = r#"
@vertex fn tint_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn tint_fs() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0);
}
"#;

/// The 3D shader: with subgroups, each fragment walks the lights of every
/// cell its subgroup touches (uniform loads, a loop that never diverges);
/// without, its own cell's.
/// Advanced's has its own part, and its material maps and clouds; Classic's
/// binds nothing it does not use (`passes::wgsl_for`).
/// (`sun`: Classic's with a sun of its own, [`fio_app::card::Fits::sun`].)
pub(crate) fn shader_3d(subgroups: bool, advanced: bool, sun: bool, rows: u32) -> String {
    whole_shader(SHADER, subgroups, advanced, sun, rows)
}

/// The sun's shadow map, compared through `shadow_cmp`: Advanced's, and
/// Classic's on a card with room for it ([`fio_app::card::Fits::sun`]).
const SUN_WGSL: &str = r#"
@group(2) @binding(13) var sun_map: texture_depth_2d;
// fioSunShadow: 1 lit .. 0 shadowed, a 5x5 tent filter in nine bilinear
// comparisons; the point moved off its surface by `sun_params.z`.
fn sun_tap(base: vec2<f32>, a: f32, b: f32, z: f32) -> f32 {
    return textureSampleCompareLevel(sun_map, shadow_cmp, base + vec2<f32>(a, b) * u.sun_params.x, z);
}
fn sun_shadow(pos: vec3<f32>, ng: vec3<f32>) -> f32 {
    if (u.sun_params.w <= 0.0) { return 1.0; }
    let clip = u.sun_m * vec4<f32>(pos + ng * u.sun_params.z, 1.0);
    let s = vec3<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5, clip.z);
    if (s.x <= 0.0 || s.x >= 1.0 || s.y <= 0.0 || s.y >= 1.0 || s.z >= 1.0) { return 1.0; }
    let uv = s.xy * u.sun_params.y;
    var base = floor(uv + 0.5);
    let fx = uv.x + 0.5 - base.x;
    let fy = uv.y + 0.5 - base.y;
    base = (base - 0.5) * u.sun_params.x;
    let uw = vec3<f32>(4.0 - 3.0 * fx, 7.0, 1.0 + 3.0 * fx);
    let us = vec3<f32>((3.0 - 2.0 * fx) / uw.x - 2.0, (3.0 + fx) / uw.y, fx / uw.z + 2.0);
    let vw = vec3<f32>(4.0 - 3.0 * fy, 7.0, 1.0 + 3.0 * fy);
    let vs = vec3<f32>((3.0 - 2.0 * fy) / vw.x - 2.0, (3.0 + fy) / vw.y, fy / vw.z + 2.0);
    var lit = 0.0;
    for (var b = 0; b < 3; b++) {
        for (var a = 0; a < 3; a++) {
            lit += uw[a] * vw[b] * sun_tap(base, us[a], vs[b], s.z);
        }
    }
    return mix(1.0, lit / 144.0, u.sun_params.w);
}
"#;
/// ... and whether it reaches a point of the air (one compared tap).
const SUN_REACHES_WGSL: &str = r#"
fn sun_reaches(p: vec3<f32>) -> f32 {
    if (u.sun_params.w <= 0.0) { return 1.0; }
    let clip = u.sun_m * vec4<f32>(p, 1.0);
    let s = vec3<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5, clip.z);
    if (s.x <= 0.0 || s.x >= 1.0 || s.y <= 0.0 || s.y >= 1.0 || s.z >= 1.0) { return 1.0; }
    return mix(1.0, textureSampleCompareLevel(sun_map, shadow_cmp, s.xy, s.z), u.sun_params.w);
}
"#;

/// Classic's own sun, where the map asks for one (`Look::classic_sun`): its
/// light at a place, in display units as a lamp's is; and whether a light is
/// out because the sun it stands in for shines. (Advanced says so itself.)
const CLASSIC_SUN_WGSL: &str = r#"
fn sun_instead(k: i32) -> bool { return u.sun_dir.w > 0.0 && is_stand_in(k); }
fn classic_sun_level(p: vec3<f32>, n: vec3<f32>) -> f32 {
    if (u.sun_dir.w <= 0.0) { return 0.0; }
    let facing = dot(n, u.sun_dir.xyz);
    if (facing <= 0.0) { return 0.0; }
    return facing * sun_shadow(p, n);
}
fn classic_sun(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> { return u.sun_col.rgb * classic_sun_level(p, n); }
"#;
const NO_CLASSIC_SUN_WGSL: &str = r#"
fn sun_instead(k: i32) -> bool { return false; }
fn classic_sun_level(p: vec3<f32>, n: vec3<f32>) -> f32 { return 0.0; }
fn classic_sun(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> { return vec3<f32>(0.0); }
"#;

/// ... on a card with no room for its map.
const NO_SUN_WGSL: &str = r#"
fn sun_reaches(p: vec3<f32>) -> f32 { return 0.0; }
fn sun_instead(k: i32) -> bool { return false; }
fn classic_sun_level(p: vec3<f32>, n: vec3<f32>) -> f32 { return 0.0; }
fn classic_sun(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> { return vec3<f32>(0.0); }
"#;

/// The wgpu instance Fio draws with. A release build of wgpu checks every
/// indirect draw's arguments in a compute pass of its own before it is drawn
/// (`InstanceFlags::VALIDATION_INDIRECT_CALL`); `FIO_INDIRECT_VALIDATION=0`
/// leaves that out, to measure what it costs. (Not for Windows as it stands:
/// without it wgpu's DX12 does not add an indirect draw's first vertex to
/// `vertex_index`.)
pub(crate) fn instance() -> wgpu::Instance {
    let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
    if std::env::var("FIO_INDIRECT_VALIDATION").is_ok_and(|v| v.trim() == "0") {
        d.flags
            .remove(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL);
    }
    wgpu::Instance::new(d)
}

/// The most rows of 128 lights a shader takes ([`MAX_LIGHTS`]).
pub(crate) const LIGHT_ROWS: u32 = (MAX_LIGHTS / 128) as u32;

/// How many rows of 128 lights the shaders of `device` take: the most of
/// four, two and one (512, 256 and 128 lights) whose uniform buffer it binds
/// whole. (A card of the least kind binds 16 KB, and 128 lights are 12.)
pub(crate) fn light_rows(device: &wgpu::Device) -> u32 {
    let rows = light_rows_in(device.limits().max_uniform_buffer_binding_size);
    rows.min(light_rows_asked())
}

/// `FIO_LIGHTS=256` or `128`: no more lights than that on any card, to
/// compare by.
fn light_rows_asked() -> u32 {
    static ASKED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = std::env::var("FIO_LIGHTS").ok();
        match asked.and_then(|v| v.trim().parse::<u64>().ok()) {
            Some(n) => light_rows_in(n * 96),
            None => LIGHT_ROWS,
        }
    })
}

/// [`light_rows`] of a card that binds `bytes` of a uniform buffer at once.
pub(crate) fn light_rows_in(bytes: u64) -> u32 {
    let fits = |rows: &u32| u64::from(*rows) * 128 * 96 <= bytes;
    [LIGHT_ROWS, LIGHT_ROWS / 2, 1]
        .into_iter()
        .find(fits)
        .unwrap_or(1)
}

/// [`shader_3d`] with the world's surfaces at `samples` a pixel.
pub(crate) fn shader_3d_many(
    subgroups: bool,
    advanced: bool,
    sun: bool,
    samples: u32,
    rows: u32,
) -> String {
    let surfaces = crate::multisample::cut_out_shader(SHADER, samples);
    whole_shader(&surfaces, subgroups, advanced, sun, rows)
}

fn whole_shader(surfaces: &str, subgroups: bool, advanced: bool, sun: bool, rows: u32) -> String {
    let mut all = crate::passes::wgsl_for(advanced, surfaces) + &fio_app::mesh_table::wgsl();
    if advanced {
        all += crate::hd_material_gpu::WGSL;
        all += crate::passes::atmosphere::CLOUD_WGSL;
        all += crate::passes::atmosphere::CLOUD_SHADE_WGSL;
    }
    if advanced || sun {
        all += SUN_WGSL;
        all += SUN_REACHES_WGSL;
    }
    all += match (advanced, sun) {
        (false, true) => CLASSIC_SUN_WGSL,
        (true, _) => NO_CLASSIC_SUN_WGSL,
        (false, false) => NO_SUN_WGSL,
    };
    let all = all
        .replace("LIGHT_ROWS_768", &(768 * rows).to_string())
        .replace("LIGHT_ROWS_N", &rows.to_string());
    if subgroups {
        all.replace("CELLS_OF(", "subgroupOr(")
    } else {
        all.replace("CELLS_OF(", "(")
    }
}

/// A light's six shader rows: its four table rows, then what the shaders
/// would otherwise derive per fragment: the box half size floored at 1 and
/// the radius squared (as the shader would round them); Advanced's decoded
/// colour times POINT_LIGHT_GAIN, and for a volume also its constant level
/// `(intensity * (1 - 0.001 / radius)^2)^2.2` (it is lit from 0.001 away).
/// A volume's box is turned by the cosine and sine that take the place of its
/// half size (1 and 0: as the world stands, and then nothing is rounded).
///
/// `size`: how big its source is (0: a point).
pub fn gpu_light_row(r: &[f32; 16], size: f32) -> [f32; 24] {
    let mut o = [0.0; 24];
    o[..16].copy_from_slice(r);
    for a in 0..3 {
        o[16 + a] = r[12 + a].max(1.0);
    }
    if fio_app::portal_lights::is_portal(r) {
        o[16..19].copy_from_slice(&fio_app::portal_lights::normal(r));
    }
    o[19] = r[7] * r[7];
    let mut gain = fio_app::hd::POINT_LIGHT_GAIN as f32;
    if r[15] > 0.0 {
        let att = 1.0 - 0.001 / r[7];
        gain *= (r[3] * att * att).max(0.0).powf(2.2);
        [o[12], o[13]] = fio_app::lightgrid::turn_of(r);
        o[11] = 0.0;
    }
    for a in 0..3 {
        o[20 + a] = r[4 + a].max(0.0).powf(2.2) * gain;
    }
    o[23] = size;
    o
}

/// Lights the shader takes (`MAX_LIGHTS`).
pub const MAX_LIGHTS: usize = 512;

// The view distance and its fog: `fio_app::view_distance` (defaults: fog on,
// [0.10, 0.10, 0.15], also the 3D view's clear colour, from 0.60 to 0.92 of
// 4096, no density, no ambient).

/// The 2D views: a grid computed per pixel, translucent silhouette fills
/// and instanced segments (outlines; a == b gives a square marker),
/// following QPainter's aliased conventions (a 1px line at x lights the
/// pixel column x; square caps).
const SHADER_2D: &str = r#"
struct V { cz: vec4<f32>, sg: vec4<f32>, minor: vec4<f32>, major: vec4<f32>, origin: vec4<f32> };
@group(0) @binding(0) var<uniform> v: V;
// World (view axes) -> target pixels (top-left origin, y down).
fn to_px(w: vec2<f32>) -> vec2<f32> {
    return v.sg.xy * 0.5 + (w - v.cz.xy) * v.cz.z * vec2<f32>(1.0, v.cz.w);
}
fn px_clip(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p.x / v.sg.x * 2.0 - 1.0, 1.0 - p.y / v.sg.y * 2.0, 0.0, 1.0);
}
// t: (pixels along a segment, 1 when it is dashed); zero for fills.
struct FO { @builtin(position) pos: vec4<f32>, @location(0) c: vec4<f32>, @location(1) t: vec2<f32> };
@vertex fn fill_vs(@location(0) p: vec2<f32>, @location(1) c: vec4<f32>) -> FO {
    var o: FO; o.pos = px_clip(to_px(p) + 0.5); o.c = c; o.t = vec2<f32>(0.0, 0.0); return o;
}
@vertex fn seg_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec2<f32>, @location(1) b: vec2<f32>,
                  @location(2) c: vec4<f32>, @location(3) w: f32) -> FO {
    let pa = to_px(a) + 0.5;
    let pb = to_px(b) + 0.5;
    var d = pb - pa;
    let l = length(d);
    if (l < 1e-4) { d = vec2<f32>(1.0, 0.0); } else { d = d / l; }
    let n = vec2<f32>(-d.y, d.x);
    // A negative width is a dashed pen of that width (Qt's DashLine).
    let h = abs(w) * 0.5;
    var ends = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    var sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    let base = select(pa - d * h, pb + d * h, ends[vi] > 0.5);
    var o: FO; o.pos = px_clip(base + n * h * sides[vi]); o.c = c;
    o.t = vec2<f32>(select(-h, l + h, ends[vi] > 0.5), select(0.0, 1.0, w < 0.0));
    return o;
}
@fragment fn colour_fs(i: FO) -> @location(0) vec4<f32> {
    // DashLine: dashes of 4 pen widths, gaps of 2 (a 1 px pen here).
    if (i.t.y > 0.5) {
        let k = i.t.x - floor(i.t.x / 6.0) * 6.0;
        if (k >= 4.0) { discard; }
    }
    return i.c;
}

@vertex fn grid_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) / 2) * 4.0 - 1.0;
    let y = f32(i32(vi) % 2) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}
fn grid_colour(k: f32) -> vec4<f32> {
    if (k == 0.0) { return v.origin; }
    if (abs(k) % 8.0 == 0.0) { return v.major; }
    return v.minor;
}
@fragment fn grid_fs(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
    let g = v.sg.z;
    let cell = floor(fc.xy);
    let w = v.cz.xy + (fc.xy - v.sg.xy * 0.5) / v.cz.z * vec2<f32>(1.0, v.cz.w);
    // Rows are drawn after columns in View2D.draw_grid: they win.
    let ky = round(w.y / g);
    if (floor(to_px(vec2<f32>(0.0, ky * g)).y) == cell.y) { return grid_colour(ky); }
    let kx = round(w.x / g);
    // (Ends in a return: Direct3D's compiler does not take a `discard` for one.)
    if (floor(to_px(vec2<f32>(kx * g, 0.0)).x) != cell.x) { discard; }
    return grid_colour(kx);
}
"#;

fn bytes(f: &[f32]) -> &[u8] {
    bytemuck::cast_slice(f)
}

/// One 2D view's camera and look, as the shader reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View2DUniform {
    pub center: [f32; 2],
    /// Pixels per world unit (physical pixels).
    pub zoom: f32,
    /// Physical pixels a point (the marks' sizes).
    pub ppp: f32,
    /// -1 when world up is screen up.
    pub ysign: f32,
    /// Grid spacing in world units; 0 hides the grid.
    pub grid: f32,
    pub background: [f32; 4],
    pub minor: [f32; 4],
    pub major: [f32; 4],
    pub origin: [f32; 4],
}

/// A view to (re)render this frame into target `slot` (0: 3D; 1..=3: 2D).
#[derive(Clone, Copy)]
pub enum ViewJob {
    D3(Camera),
    /// Split screen's second player ([`SECOND_SLOT`]).
    Second(Camera),
    D2 {
        slot: usize,
        pool: usize,
        u: View2DUniform,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Vertical field of view in degrees (Classic Play: 90).
    pub fov_y: f32,
    /// Near plane (Classic: 0.1).
    pub near: f32,
    /// `(forward, up)` when the view is not yaw and pitch about world Y:
    /// Play in a gravity frame, the view rolled (`view_basis`).
    pub view: Option<[[f32; 3]; 2]>,
    /// A portal view's near plane: the world plane `(n, d)` (inside where
    /// `n . p + d >= 0`) the projection clips to instead
    /// (`_calculate_oblique_projection`, Lengyel's oblique near plane).
    pub clip: Option<[f32; 4]>,
}

impl Camera {
    pub fn forward(&self) -> [f32; 3] {
        if let Some([forward, _]) = self.view {
            return forward;
        }
        let (sy, cy, sp, cp) = (
            self.yaw.sin(),
            self.yaw.cos(),
            self.pitch.sin(),
            self.pitch.cos(),
        );
        [cy * cp, sp, sy * cp]
    }
    /// Right and up unit vectors of the view.
    pub fn basis(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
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
        let up = self.view.map_or([0.0, 1.0, 0.0], |[_, up]| up);
        let s = norm(cross(f, up));
        let u = cross(s, f);
        (f, s, u)
    }
    /// World-space ray direction through normalised device coords (-1..1, y up).
    pub fn ray(&self, ndc: [f32; 2], aspect: f32) -> [f32; 3] {
        let (f, s, u) = self.basis();
        let t = (self.fov_y.to_radians() / 2.0).tan();
        let (a, b) = (ndc[0] * t * aspect, ndc[1] * t);
        [
            f[0] + s[0] * a + u[0] * b,
            f[1] + s[1] * a + u[1] * b,
            f[2] + s[2] * a + u[2] * b,
        ]
    }
    /// What a cut view's (`clip`) depth `d` at `(x, y)` (-1..1, y up) stands
    /// for: `r[3] / (d - (r[0] * x + r[1] * y + r[2]))` along the view. Zeros:
    /// the view is not cut.
    pub(crate) fn cut_depth(&self, aspect: f32, far: f32) -> [f32; 4] {
        if self.clip.is_none() {
            return [0.0; 4];
        }
        let p = self.projection(aspect, far);
        [p[2] / p[0], p[6] / p[5], -p[10], p[14]]
    }
    /// Column-major view-projection (right-handed, Y up, depth 0..1).
    pub(crate) fn view_proj(&self, aspect: f32, far: f32) -> [f32; 16] {
        let (f, s, u) = self.basis();
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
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
        let proj = self.projection(aspect, far);
        let mut out = [0.0f32; 16];
        for c in 0..4 {
            for r in 0..4 {
                out[c * 4 + r] = (0..4).map(|k| proj[k * 4 + r] * view[c * 4 + k]).sum();
            }
        }
        out
    }
    /// [`Camera::view_proj`] of places from the eye (`clip_of`): the last
    /// column is the projection's own.
    fn eye_proj(&self, aspect: f32, far: f32) -> [f32; 16] {
        let mut vp = self.view_proj(aspect, far);
        vp[12..].copy_from_slice(&self.projection(aspect, far)[12..]);
        vp
    }
    fn projection(&self, aspect: f32, far: f32) -> [f32; 16] {
        let (near, t) = (self.near, (self.fov_y.to_radians() / 2.0).tan());
        let mut proj = [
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
        if let Some([nx, ny, nz, d]) = self.clip {
            // The plane in view space, then the projection's third row
            // replaced so its near plane is that one and its far plane goes
            // through the frustum's far corner on the plane's side (depth
            // 0..1: the row is `C / (C . Q)`, `Q` that corner).
            let (f, s, u) = self.basis();
            let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let n = [nx, ny, nz];
            let c = [dot(s, n), dot(u, n), -dot(f, n), dot(n, self.pos) + d];
            let q = [
                if c[0] >= 0.0 { 1.0 } else { -1.0 } / proj[0],
                if c[1] >= 0.0 { 1.0 } else { -1.0 } / proj[5],
                -1.0,
                (1.0 + proj[10]) / proj[14],
            ];
            let cq = c[0] * q[0] + c[1] * q[1] + c[2] * q[2] + c[3] * q[3];
            if cq.abs() > 1e-12 {
                for k in 0..4 {
                    proj[k * 4 + 2] = c[k] / cq;
                }
            }
        }
        proj
    }
}

/// A frame read back from the window surface (RGBA8, tightly packed).
pub struct Capture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Capture {
    /// (unique colours, fraction of pixels differing from pixel (0,0)).
    pub fn stats(&self) -> (usize, f32) {
        let mut set = std::collections::HashSet::new();
        let first = [self.rgba[0], self.rgba[1], self.rgba[2]];
        let mut diff = 0usize;
        for px in self.rgba.chunks_exact(4) {
            let p = [px[0], px[1], px[2]];
            set.insert(p);
            diff += (p != first) as usize;
        }
        (set.len(), diff as f32 / (self.rgba.len() / 4).max(1) as f32)
    }
    /// Binary PPM (P6), viewable and convertible everywhere.
    pub fn write_ppm(&self, path: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(path, self.ppm())
    }
    pub fn ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        out.reserve(self.rgba.len() / 4 * 3);
        for px in self.rgba.chunks_exact(4) {
            out.extend_from_slice(&px[..3]);
        }
        out
    }
}

struct Target {
    size: [u32; 2],
    view: wgpu::TextureView,
    depth: Option<wgpu::TextureView>,
    id: egui::TextureId,
    /// What the target holds (a hash of camera, size and scene generation).
    drawn: Option<u64>,
    /// Advanced's frame targets for this view (3D only, made on its first
    /// HD frame at this size).
    hd: Option<crate::hd_post::HdTarget>,
    /// What Classic draws into before the edge filter (`Gfx::antialias`).
    edge: Option<crate::hd_post::EdgeTarget>,
    /// What the opaque world is drawn into at more samples a pixel.
    multi: Option<Multi>,
    /// The copy of the frame the passes read (passes.rs `Read::COLOUR`;
    /// 3D only, made on the first frame that asks, at this size and the
    /// renderer's colour format).
    colour_copy: Option<(wgpu::TextureFormat, wgpu::TextureView)>,
    /// The light group with the copy and this target's depth bound (the
    /// frame's reads), and the light group's version, whose it is (Advanced's
    /// or Classic's) and the copy's format it was made with.
    frame_bind: Option<((u64, bool, Option<wgpu::TextureFormat>), wgpu::BindGroup)>,
}

/// The 1x1 stand-ins the light group holds for the frame's colour copy
/// and depth until the view's pass is split (passes.rs), and the frame's
/// sampler (linear, clamped: `GL_LINEAR` on the copy).
struct FrameStandIn {
    colour: wgpu::TextureView,
    depth: wgpu::TextureView,
    samp: wgpu::Sampler,
}

impl ViewJob {
    fn slot(&self) -> usize {
        match self {
            ViewJob::D3(_) => 0,
            ViewJob::D2 { slot, .. } => *slot,
            ViewJob::Second(_) => SECOND_SLOT,
        }
    }
}

/// The slots the UI shows: the 3D view, the 2D views, and the 3D view of
/// split screen's second player.
pub const UI_VIEWS: usize = 5;
pub const SECOND_SLOT: usize = 4;
/// Whether target `slot` is a player's own 3D view.
fn is_3d(slot: usize) -> bool {
    slot == 0 || slot == SECOND_SLOT
}
/// The first target slot of the portal views, and how many there are.
const PORTAL_SLOT: usize = UI_VIEWS;
const MAX_PORTALS: usize = fio_app::portal_views::MAX_PORTALS;
/// The first target slot of the mirrors' views, and how many there are.
const MIRROR_SLOT: usize = PORTAL_SLOT + MAX_PORTALS;
const MAX_MIRRORS: usize = fio_app::mirror_views::MAX_MIRRORS;
/// The view target a reflection probe's faces are drawn into.
const PROBE_SLOT: usize = MIRROR_SLOT + MAX_MIRRORS;

/// The HDR target's format.
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// A GPU copy of one scene pool.
pub(crate) struct GpuPool {
    pub(crate) buf: wgpu::Buffer,
    pub(crate) len: u32,
    usage: wgpu::BufferUsages,
    /// The element ranges the last sync wrote (the whole pool on a full
    /// upload).
    changed: Vec<std::ops::Range<usize>>,
    /// The last sync made the buffer again: what binds it must too.
    moved: bool,
}

impl GpuPool {
    pub(crate) fn new(device: &wgpu::Device, usage: wgpu::BufferUsages) -> Self {
        GpuPool {
            buf: buffer(device, 4, usage),
            len: 0,
            usage,
            changed: Vec::new(),
            moved: false,
        }
    }

    /// Upload what changed: the dirty ranges, or everything when the pool
    /// was rebuilt or outgrew the buffer (which grows geometrically).
    /// Returns the bytes written.
    pub(crate) fn sync<T: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        pool: &mut Pool<T>,
    ) -> usize {
        let elem = std::mem::size_of::<T>();
        self.changed.clear();
        self.moved = false;
        let ups = pool.take_uploads();
        if ups == Uploads::None {
            return 0;
        }
        let need = (pool.data.len() * elem) as u64;
        let mut full = ups == Uploads::Full;
        if need > self.buf.size() {
            self.buf = buffer(device, need.next_power_of_two(), self.usage);
            (full, self.moved) = (true, true);
        }
        self.len = pool.data.len() as u32;
        let all: &[u8] = bytemuck::cast_slice(&pool.data);
        if full {
            if !all.is_empty() {
                queue.write_buffer(&self.buf, 0, all);
            }
            self.changed.push(0..pool.data.len());
            return all.len();
        }
        let Uploads::Ranges(ranges) = ups else {
            return 0;
        };
        self.changed = ranges;
        crate::uploads::write_ranges(queue, &self.buf, &pool.data, &self.changed)
    }
}

/// What a panel's own window shows this frame.
pub struct PanelFrame {
    pub id: fio_app::docks::DockId,
    pub prims: Vec<egui::ClippedPrimitive>,
    pub ppp: f32,
    /// Its inside, in pixels.
    pub size: (u32, u32),
    /// What changed since the window drawn before it.
    pub textures: egui::TexturesDelta,
}

struct PanelSurface {
    id: fio_app::docks::DockId,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

pub struct Gfx {
    /// `None`: no window (tests); its frames are refused.
    surface: Option<wgpu::Surface<'static>>,
    /// The windows of panels outside Fio's ([`Gfx::add_panel`]).
    panels: Vec<PanelSurface>,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    /// The start's grey ([`Gfx::frame`]).
    grey: Option<fio_app::grey_start::GreyPass>,
    pub device: wgpu::Device,
    /// The pipelines not made yet, and the threads making them.
    pub later: crate::later::Device,
    pub queue: crate::uploads::Queue,
    config: wgpu::SurfaceConfiguration,
    pub egui: egui_wgpu::Renderer,
    pipeline: Sampled,
    /// All that is Advanced's, once someone picks it (advanced.rs).
    advanced: Option<Box<advanced::Advanced>>,
    /// The lighting asked for, which [`Gfx::lighting`] is once it is made;
    /// and what came of making it, for the app to tell.
    wanted: fio_app::quality::Lighting,
    pub news: Option<Result<(), String>>,
    /// Advanced's settings, kept for when it is made.
    hd_set: advanced::Set,
    /// What went wrong on the card that nobody asked about.
    pub trouble: Arc<Trouble>,
    /// The card was lost while Advanced was being made.
    pub lost_to_advanced: bool,
    /// A failure of Advanced's asked for (advanced.rs).
    fault: Option<advanced::Fault>,
    /// The GUI screens' pass (gui_gfx.rs).
    gui: crate::gui_gfx::GuiPass,
    /// The 2D views' icons, wireframes and links (marks_gfx.rs).
    pub marks: crate::marks_gfx::Marks2D,
    /// The scene passes (passes.rs), in draw order within each stage.
    passes: Vec<Box<dyn crate::passes::ScenePass>>,
    /// The shadow maps (passes/shadows.rs): held here, since the world's
    /// surfaces read them through the light group; and the array version
    /// the light group was made with.
    shadows: crate::passes::shadows::Shadows,
    shadow_bind_seen: u64,
    /// `hd_graphics.HD_HIGH`, or `--hd-preset`'s values for this run.
    hd_preset: fio_app::hd::HdPreset,
    /// ... before Settings > Advanced's rows, and those.
    preset_asked: fio_app::hd::HdPreset,
    graphics: Graphics,
    /// The console's `antialiasing`, and Classic's filter while it is on.
    antialias: fio_app::antialias::Antialias,
    /// Whether simple lighting's picture ends with the edge filter until
    /// someone chooses (`Knob::Antialiasing`; full lighting's preset has its).
    edge_filter_own: bool,
    edge_filter: Option<crate::hd_post::EdgeFilter>,
    /// Classic's and Advanced's while it is samples.
    resolvers: [Option<Resolver>; 2],
    /// The console's `reflections off` (`Scene::no_reflections`).
    no_reflections: bool,
    /// The last frame's time acquiring and presenting its image, in ms, and
    /// when it was presented (`r_presentation`).
    pub presented: Option<(f64, std::time::Instant)>,
    /// When the renderer started (`_env_started`: the grain's drift), and
    /// the clock read from it when the frame was handed over (`apply`, on
    /// the main thread: a scripted run's frame clock, `fio_app::clock`).
    started: std::time::Instant,
    clock: f64,
    /// How the 3D view is lit.
    lighting: fio_app::quality::Lighting,
    /// Advanced's exposure: the base (`hd_graphics.base_exposure`, indoor,
    /// worked out when the lights change) times `2 ** EV` of the look.
    hd_exposure: f64,
    hd_base_exposure: f64,
    /// The view's own, before the look's exposure (`_env_base_exposure`).
    view_base_exposure: f64,
    /// The sky Advanced lights with this frame, every shadow caster's box by
    /// brush slot (the openness), how far of the scene's casters they have
    /// been brought, what of the scene the sky volume was made for, and the 3D
    /// view's last eye.
    hd_outdoor_exposure: f64,
    hd_sky: fio_app::hd::Sky,
    caster_boxes: Vec<Option<([f64; 3], [f64; 3])>>,
    caster_boxes_seen: Option<u64>,
    env_scene_seen: Option<(u64, fio_app::hd::Sky, Option<crate::hd_env::Bounces>)>,
    /// The Lights' cookie images (cookies.rs), both renderers.
    cookies: crate::cookies::Cookies,
    /// The 3D view's eye when last drawn (at first: where it will be).
    pub last_cam: [f64; 3],
    /// Which way it looked, if anybody said.
    pub last_look: Option<[f64; 3]>,
    /// The finish of the 3D view (`scene.look`) and the `look_version`
    /// it was copied at.
    look: fio_app::hd::Look,
    look_seen: Option<u64>,
    /// The clouds' noise (`fio_app::clouds`): one clear texel until a map
    /// has clouds and it is made.
    clouds: wgpu::TextureView,
    /// Classic's sky-cycle tint pass.
    tint_pipe: crate::later::RenderPipeline,
    fill_pipe: crate::later::RenderPipeline,
    seg_pipe: crate::later::RenderPipeline,
    grid_pipe: crate::later::RenderPipeline,
    /// Uniforms, one for each target slot.
    ubufs: Vec<wgpu::Buffer>,
    binds: Vec<wgpu::BindGroup>,
    view_layout: wgpu::BindGroupLayout,
    /// The 3D view's tables (`fio_app::mesh_table`): the corners, drawn from,
    /// and the faces' and objects' rows, read from group 0.
    tris: GpuPool,
    faces: GpuPool,
    objects: GpuPool,
    fills: [GpuPool; 3],
    segs: [GpuPool; 3],
    overlay: [GpuPool; 3],
    /// 0: the 3D view, 1..=3 the 2D views, [`SECOND_SLOT`], then the portal views
    /// ([`PORTAL_SLOT`]..).
    targets: [Option<Target>; PROBE_SLOT + 1],
    /// The reflection probes' pictures (probe_gfx.rs).
    pub probes: crate::probe_gfx::Probes,
    /// Play's portal views (portal_gfx.rs), the portals' rows as the scene
    /// last gave them and their version, whether apertures are drawn
    /// depth-clamped.
    portal: crate::portal_gfx::PortalPass,
    portal_rows: Vec<fio_app::portal_views::PortalRow>,
    portal_rows_seen: Option<u64>,
    /// The apertures the last frame drew, for each player's view: those in
    /// view (`Scene::sync_portal_lights`).
    portals_shown: [Vec<usize>; 2],
    /// The sprites' lists for portal views (`Sprites::portal_views`), and
    /// each portal slot's this frame.
    portal_views: Vec<(usize, usize)>,
    /// Where Player 2's begin, of those and of `mirror_nodes`.
    portal_second: usize,
    mirror_second: usize,
    portal_lists: [Option<usize>; MAX_PORTALS],
    /// The mirrors (mirror_gfx.rs): those the 3D view may show, as the
    /// scene last gave them, and which of them each mirror slot now draws.
    mirror: crate::mirror_gfx::MirrorPass,
    mirrors: Vec<fio_app::mirror_views::Mirror>,
    mirror_nodes: Vec<fio_app::mirror_views::Node>,
    /// The part of the target drawn (x, y, width, height): of a mirror's
    /// picture, what shows; `None`: all.
    view_part: Option<[u32; 4]>,
    mirrors_seen: Option<u64>,
    /// Play's drops on the lens (`fio_app::lens_water`), and their pass.
    /// (The second player's after the first's.)
    pub lens_drops: [Vec<[f32; 8]>; 2],
    lens: Option<crate::lens_gfx::Lens>,
    mirror_slots: [usize; MAX_MIRRORS],
    /// egui texture updates not yet applied (kept across a lost frame).
    pending: egui::TexturesDelta,
    tex_layout: wgpu::BindGroupLayout,
    textures: TexArray,
    light_buf: wgpu::Buffer,
    light_bind: wgpu::BindGroup,
    /// Moves whenever `light_bind` is made again (the frame groups follow).
    light_version: u64,
    /// What the light group holds for the frame's reads until a split.
    frame_stand_in: FrameStandIn,
    /// `scene.lights_version` last packed, and how many lights that gave.
    lights_seen: Option<u64>,
    /// The Effects' lights and exposure lamps packed (`effects::Effects`
    /// versions), and the reach of every packed light: the light grid is
    /// made again only when one moved or reached further (a flickering
    /// fire changes its intensity alone).
    /// (Effects' lights, their lamps, the armed projectiles' lights and
    /// how many) last packed.
    fx_lights_seen: Option<(u64, (u64, u64, u64), (u64, u64, u64), (usize, u64))>,
    /// Whether Advanced's own sun shone then ([`Gfx::own_sun`]).
    own_sun_seen: bool,
    /// What the lamps were packed brighter by ([`Gfx::classic_gain`]).
    gain_seen: f32,
    reach_seen: Option<Vec<fio_app::lightgrid::Reach>>,
    /// The Spotlights' cells, kept from one light grid to the next.
    grid_memory: fio_app::lightgrid::Memory,
    light_count: usize,
    /// The water's clock, seconds: its waves' and its caustics'.
    water_time: f32,
    /// A procedural sky's: it stands still while editing.
    sky_time: f64,
    water_started: std::time::Instant,
    light_layout: wgpu::BindGroupLayout,
    /// The light grid's uniform rows and its cells (built when the lights
    /// change, never per frame).
    grid_params: [f32; 8],
    cull: Cull,
    cluster_buf: wgpu::Buffer,
    /// The view distance and its fog (`engine/view_distance.py`), as the
    /// console last set them: the far plane, the fog band and colour (also
    /// the clear colour) and the ambient light. Copied in only when changed.
    pub fog: fio_app::view_distance::FogUniform,
    /// The second player's, where they see less far or farther (Big World,
    /// one of the two seen from overhead).
    pub fog_second: Option<fio_app::view_distance::FogUniform>,
    /// Drop nodraw faces in the 3D view (Play, or Filter > Nodraw off).
    pub hide_nodraw: bool,
    /// View > Display's mode, as Play shows it while playing.
    pub display: Display,
    /// The Overlay display's pipeline.
    line_pipe: Option<Sampled>,
    /// Play: editor-only entity markers are dropped (`FACE_EDITOR_MARKER`).
    pub playing: bool,
    /// Bytes uploaded / views rendered by the last frame (status bar).
    pub uploaded_last: usize,
    pub views_drawn_last: usize,
    /// The last drawn 3D view's pass work (kept while nothing is drawn).
    pub view_work: ViewWork,
    /// The lights as they were packed last, 16 floats each, and which of
    /// them are Lights' and LightVolumes' (a bit each).
    light_rows: Vec<f32>,
    lamps: Vec<bool>,
    /// What Classic has of the card.
    card: fio_app::card::Fits,
    /// Rows of 128 lights the shaders take on this card ([`light_rows`]).
    lights_taken: u32,
    /// How much graphics memory is in use.
    pub memory: fio_app::gpu_memory::Meter,
    /// What each view's picture and the frame took (frame_figures.rs).
    pub figures: crate::frame_figures::FrameFigures,
    /// The adapter in use (`--bench` reports it).
    pub adapter_info: wgpu::AdapterInfo,
}

/// What drawing a 3D view took besides its passes and draws (`figures`): the
/// texture copies made of its colour and of its depth, and the work
/// done outside its pass between two stages (hooks, Advanced's resolve).
/// `--frames` prints it for the last drawn view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewWork {
    pub colour_copies: u32,
    pub depth_copies: u32,
    pub hooks: u32,
}

/// GPU chunk culling of the triangle table (`fio_app::cull`).
struct Cull {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    planes: wgpu::Buffer,
    bounds: wgpu::Buffer,
    args: wgpu::Buffer,
    bind: wgpu::BindGroup,
    cpu: fio_app::cull::ChunkBounds,
    /// Chunks the buffers hold room for.
    capacity: usize,
}

impl Cull {
    fn new(device: &wgpu::Device) -> Cull {
        let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cull"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform),
                entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
                entry(2, wgpu::BufferBindingType::Storage { read_only: false }),
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cull"),
            source: wgpu::ShaderSource::Wgsl(fio_app::cull::cull_shader().into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cull"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cull"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("cull"),
            compilation_options: Default::default(),
            cache: None,
        });
        let planes = buffer(device, 128, wgpu::BufferUsages::UNIFORM);
        let (bounds, args, bind) = Self::buffers(device, &layout, &planes, 64);
        Cull {
            pipeline,
            layout,
            planes,
            bounds,
            args,
            bind,
            cpu: Default::default(),
            capacity: 64,
        }
    }

    fn buffers(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        planes: &wgpu::Buffer,
        chunks: usize,
    ) -> (wgpu::Buffer, wgpu::Buffer, wgpu::BindGroup) {
        let bounds = buffer(device, (chunks * 32) as u64, wgpu::BufferUsages::STORAGE);
        let args = buffer(
            device,
            (chunks * 16) as u64,
            wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_SRC,
        );
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cull"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: planes.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: bounds.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: args.as_entire_binding(),
                },
            ],
        });
        (bounds, args, bind)
    }

    /// Re-derive the boxes of the chunks of the corners in `changed`: those
    /// written, and those drawn elsewhere or not at all now. Upload them.
    /// Returns the bytes written.
    fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        tables: fio_app::mesh_table::Tables<'_>,
        changed: &[std::ops::Range<usize>],
    ) -> usize {
        if changed.is_empty()
            && tables.corners.len().div_ceil(fio_app::cull::CHUNK_VERTS) == self.cpu.rows.len()
        {
            return 0;
        }
        let mut dirty = self.cpu.update(tables, changed);
        let n = self.cpu.rows.len();
        if n > self.capacity {
            self.capacity = n.next_power_of_two();
            (self.bounds, self.args, self.bind) =
                Self::buffers(device, &self.layout, &self.planes, self.capacity);
            dirty = std::iter::once(0..n).collect();
        }
        crate::uploads::write_ranges(queue, &self.bounds, &self.cpu.rows, &dirty)
    }

    fn chunks(&self) -> u32 {
        self.cpu.rows.len() as u32
    }

    /// Record the culling pass for view-projection `vp`, `eye` its camera
    /// and the view distance.
    fn record(
        &self,
        queue: &crate::uploads::Queue,
        enc: &mut wgpu::CommandEncoder,
        vp: &[f32; 16],
        eye: [f32; 4],
    ) {
        let n = self.chunks();
        let mut u: Vec<f32> = fio_app::cull::planes_of(vp)
            .iter()
            .flatten()
            .copied()
            .collect();
        u.extend([f32::from_bits(n), 0.0, 0.0, 0.0]);
        u.extend(eye);
        queue.write_buffer(&self.planes, 0, bytes(&u));
        // `FIO_CULL_TELL=1`: what this view's culling leaves of the brushes
        // that are loaded, and how far off those are (worked out here as
        // the shader does it).
        if std::env::var_os("FIO_CULL_TELL").is_some() {
            let planes = fio_app::cull::planes_of(vp);
            let (mut all, mut left, mut bands) = (0u64, 0u64, [0u64; 5]);
            for row in &self.cpu.rows {
                let tris = row[3].max(0.0) as u64 / 3;
                all += tris;
                if fio_app::cull::visible(row, &planes, eye) {
                    left += tris;
                }
                let d2: f32 = (0..3)
                    .map(|k| (row[k] - eye[k]).max(eye[k] - row[4 + k]).max(0.0).powi(2))
                    .sum();
                bands[((d2.sqrt() / 1024.0) as usize).min(4)] += tris;
            }
            // (And what a shorter view distance would leave of this view.)
            let at_most = |far: f32| -> u64 {
                let eye = [eye[0], eye[1], eye[2], far];
                let seen = |r: &&[f32; 8]| fio_app::cull::visible(r, &planes, eye);
                let rows = self.cpu.rows.iter().filter(seen);
                rows.map(|r| r[3].max(0.0) as u64 / 3).sum()
            };
            let shorter = [512.0, 1024.0, 1536.0].map(at_most);
            eprintln!("cull tell: at 512, 1,024 and 1,536 units this view would draw {shorter:?}");
            let mut wide: Vec<f32> = (self.cpu.rows.iter().filter(|r| r[3] > 0.0))
                .map(|r| (0..3).map(|k| r[4 + k] - r[k]).fold(0.0, f32::max))
                .collect();
            wide.sort_by(f32::total_cmp);
            let at = |q: usize| wide.get(wide.len() * q / 100).copied().unwrap_or(0.0);
            eprintln!(
                "cull tell: eye {:.0?} view distance {:.0}: {left} of {all} loaded triangles drawn; loaded by distance, each 1,024 units and beyond 4,096: {bands:?}; {} chunks, their longest side: a tenth under {:.0}, half under {:.0}, nine tenths under {:.0}",
                &eye[..3],
                eye[3],
                wide.len(),
                at(10),
                at(50),
                at(90)
            );
        }
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cull"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.dispatch_workgroups(n.div_ceil(64), 1, 1);
    }
}

/// The brush textures on the GPU: one array per size class
/// (`textures::BUCKETS`), each made when its first texture arrives (an
/// unused class binds a 1 x 1 placeholder). Layers are uploaded once, as
/// the texture table adds them, and their CPU copies dropped.
pub struct TexArray {
    buckets: Arrays,
    /// The texture table's `map` on the GPU with how far each has scrolled
    /// ([`MAP_WIDTH`] to a row), its capacity in entries, and the
    /// `map_version` and the scrolls it holds.
    map: wgpu::Texture,
    map_cap: usize,
    pub map_seen: Option<u64>,
    scrolls_seen: u64,
    placeholder: wgpu::TextureView,
    sampler: wgpu::Sampler,
    anisotropy: u16,
    pub bind: wgpu::BindGroup,
}

impl TexArray {
    fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        let mut entries: Vec<wgpu::BindGroupLayoutEntry> = (0..fio_app::textures::BUCKETS.len()
            as u32)
            .map(|b| wgpu::BindGroupLayoutEntry {
                binding: b,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            })
            .collect();
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: SAMPLER_BINDING,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: MAP_BINDING,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        });
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("textures"),
            entries: &entries,
        })
    }

    /// Repeat, trilinear, and `anisotropy` anisotropic filtering (1 for none).
    fn sampler(device: &wgpu::Device, anisotropy: u16) -> wgpu::Sampler {
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("brush textures"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: anisotropy.clamp(1, 16),
            ..Default::default()
        })
    }

    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> TexArray {
        let anisotropy = fio_app::settings::surface_anisotropy(0);
        let sampler = Self::sampler(device, anisotropy);
        let buckets = Arrays::new("brush textures", TEXTURE_FORMAT);
        let placeholder = buckets.array(device, 1, 1, 1).expect("a texel").view;
        let map_cap = MAP_WIDTH as usize;
        let map = Self::map_texture(device, map_cap);
        let bind = Self::bind_group(device, layout, &buckets.of, &placeholder, &sampler, &map);
        TexArray {
            buckets,
            map,
            map_cap,
            map_seen: None,
            scrolls_seen: 0,
            placeholder,
            sampler,
            bind,
            anisotropy,
        }
    }

    fn map_texture(device: &wgpu::Device, entries: usize) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("texture map"),
            size: wgpu::Extent3d {
                width: MAP_WIDTH,
                height: (entries as u32).div_ceil(MAP_WIDTH),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    /// Write `rows` of the map from `at` on: whole lines, or one entry.
    /// Returns the bytes written.
    fn write_map(&self, queue: &crate::uploads::Queue, at: u32, rows: &[[u32; 4]]) -> usize {
        let width = (rows.len() as u32).min(MAP_WIDTH);
        let size = wgpu::Extent3d {
            width,
            height: (rows.len() as u32).div_ceil(MAP_WIDTH),
            depth_or_array_layers: 1,
        };
        let line = width * std::mem::size_of::<[u32; 4]>() as u32;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.map,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: at % MAP_WIDTH,
                    y: at / MAP_WIDTH,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(rows),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(line),
                rows_per_image: None,
            },
            size,
        );
        std::mem::size_of_val(rows)
    }

    fn bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        buckets: &[Option<Array>],
        placeholder: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        map: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        let mut entries: Vec<wgpu::BindGroupEntry> = buckets
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: wgpu::BindingResource::TextureView(
                    b.as_ref().map_or(placeholder, |b| &b.view),
                ),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: SAMPLER_BINDING,
            resource: wgpu::BindingResource::Sampler(sampler),
        });
        let map = map.create_view(&Default::default());
        entries.push(wgpu::BindGroupEntry {
            binding: MAP_BINDING,
            resource: wgpu::BindingResource::TextureView(&map),
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("textures"),
            layout,
            entries: &entries,
        })
    }

    /// Make room for the layers `t` allocated since the last call, upload
    /// the layers whose pixels have arrived (then map their texture ids to
    /// them), and copy the id -> layer table when it changed. Returns the
    /// bytes uploaded; nothing to do is a few compares.
    fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        layout: &wgpu::BindGroupLayout,
        t: &mut fio_app::textures::Textures,
    ) -> usize {
        let limit = device
            .limits()
            .max_texture_array_layers
            .min(fio_app::textures::MAX_LAYERS);
        t.hold_to(limit);
        let (mut rebound, moved) = (false, self.buckets.moved());
        loop {
            match self.buckets.fit(device, queue, &t.places, limit) {
                Fit::Same => break,
                Fit::New => rebound = true,
                // Smaller, and asked again; as small as can be: without.
                Fit::Refused => self.buckets.stuck = !t.refused(),
            }
        }
        if self.buckets.moved() != moved {
            // What was drawn already is, from its place now.
            for (layer, id) in (0..t.layers.len()).zip(0..) {
                if t.is_shown(id) {
                    t.uploaded(layer, id);
                }
            }
        }
        let mut bytes = 0;
        for (layer, id) in std::mem::take(&mut t.ready) {
            // On the GPU from now on; a growth copies it there.
            let mips = std::mem::take(&mut t.layers[layer].mips);
            let at = t.places.at(layer);
            if let Some(array) = self.buckets.at(at) {
                bytes += crate::tex_arrays::upload(queue, array, at.index, &mips);
                t.uploaded(layer, id);
            }
        }
        if self.map_seen != Some(t.map_version) {
            self.map_seen = Some(t.map_version);
            if t.map.len() > self.map_cap {
                self.map_cap = t.map.len().next_power_of_two();
                self.map = Self::map_texture(device, self.map_cap);
                rebound = true;
            }
            let mut rows: Vec<[u32; 4]> = t.map.iter().map(|&slot| [slot, 0, 0, 0]).collect();
            for &(id, [x, y]) in t.scrolled() {
                rows[id as usize][1..3].copy_from_slice(&[x.to_bits(), y.to_bits()]);
            }
            // (Whole lines.)
            rows.resize(rows.len().next_multiple_of(MAP_WIDTH as usize), [0; 4]);
            bytes += self.write_map(queue, 0, &rows);
        } else if self.scrolls_seen != t.scrolls_version {
            for &(id, [x, y]) in t.scrolled() {
                let row = [t.map[id as usize], x.to_bits(), y.to_bits(), 0];
                bytes += self.write_map(queue, id, &[row]);
            }
        }
        self.scrolls_seen = t.scrolls_version;
        if rebound {
            self.bind = Self::bind_group(
                device,
                layout,
                &self.buckets.of,
                &self.placeholder,
                &self.sampler,
                &self.map,
            );
        }
        bytes
    }
}

#[cfg(test)]
impl TexArray {
    pub fn for_tests(device: &wgpu::Device) -> TexArray {
        TexArray::new(device, &TexArray::layout(device))
    }

    pub fn sync_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        t: &mut fio_app::textures::Textures,
    ) {
        self.sync(device, queue, &TexArray::layout(device), t);
    }

    pub fn arrays(&self) -> &Arrays {
        &self.buckets
    }

    pub fn refuse_over(&mut self, bytes: u64) {
        self.buckets.refuse_over = Some(bytes);
    }
}

const SAMPLER_BINDING: u32 = 8;
const MAP_BINDING: u32 = 9;
/// Texture ids to a line of the map (the shaders' `tex_row`).
const MAP_WIDTH: u32 = 256;

fn make_tex(
    device: &wgpu::Device,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn light_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    lights: &wgpu::Buffer,
    clusters: &wgpu::Buffer,
    shadows: &crate::passes::shadows::Shadows,
    frame: [&wgpu::TextureView; 2],
    frame_samp: &wgpu::Sampler,
    env: Option<&crate::hd_env::HdEnv>,
    sun: bool,
    cookies: &crate::cookies::Cookies,
) -> wgpu::BindGroup {
    let [s2, s3, s4] = shadows.bind_entries();
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: lights.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: clusters.as_entire_binding(),
        },
        s2,
        s3,
        s4,
        // The frame's reads (passes.rs): its colour copy and depth.
        wgpu::BindGroupEntry {
            binding: 5,
            resource: wgpu::BindingResource::TextureView(frame[0]),
        },
        wgpu::BindGroupEntry {
            binding: 6,
            resource: wgpu::BindingResource::TextureView(frame[1]),
        },
        wgpu::BindGroupEntry {
            binding: 7,
            resource: wgpu::BindingResource::Sampler(frame_samp),
        },
        // The light cookies (cookies.rs).
        wgpu::BindGroupEntry {
            binding: 12,
            resource: wgpu::BindingResource::Sampler(&cookies.samp),
        },
        wgpu::BindGroupEntry {
            binding: 14,
            resource: wgpu::BindingResource::TextureView(&cookies.view),
        },
    ];
    if sun || env.is_some() {
        entries.push(wgpu::BindGroupEntry {
            binding: 13,
            resource: wgpu::BindingResource::TextureView(shadows.sun_view()),
        });
    }
    if let Some(env) = env {
        // Advanced's environment (hd_env.rs).
        let mut own = |binding, view| {
            entries.push(wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            })
        };
        own(10, &env.vol_view);
        own(11, env.reflections());
        own(15, &env.clouds);
        own(16, &env.bounce_view);
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("lights"),
        layout,
        entries: &entries,
    })
}

/// The lights' group (group 2) as one renderer has it: Advanced's with its
/// environment, and with the `sun`'s map in both on a card with room for it.
fn light_layout(device: &wgpu::Device, hd: bool, sun: bool) -> wgpu::BindGroupLayout {
    let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let frame = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    };
    let texture = |sample_type| wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let mut entries = vec![
        buffer(0, wgpu::BufferBindingType::Uniform),
        buffer(1, wgpu::BufferBindingType::Storage { read_only: true }),
        // The frame's reads (passes.rs): the colour copy, the depth, their
        // sampler.
        frame(
            5,
            texture(wgpu::TextureSampleType::Float { filterable: true }),
        ),
        frame(6, texture(wgpu::TextureSampleType::Depth)),
        frame(
            7,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ),
    ];
    // The shadow maps (passes/shadows.rs): 2, 3, 4.
    entries.extend(crate::passes::shadows::layout_entries());
    entries.extend(crate::cookies::layout_entries());
    if hd {
        entries.extend(crate::hd_env::layout_entries());
    }
    if hd || sun {
        entries.push(crate::passes::sun_map::layout_entry());
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("lights"),
        entries: &entries,
    })
}

/// The pipeline of the world's surfaces (`fs`), or of the Overlay display's
/// lines over them (`lines`: `draw_triangle_overlay`, white, pulled towards
/// the eye so a line wins against its own surface).
fn world_pipe(
    b: &crate::passes::Build<'_>,
    shader: &crate::later::ShaderModule,
    own: &[&wgpu::BindGroupLayout],
    lines: bool,
) -> Sampled {
    // The corners' table (`mesh_table::Corner`), the same in every one.
    let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Uint32];
    let surfaces = b.hd && !lines;
    let vs = match (lines, b.hd) {
        (true, _) => "lines_vs",
        (false, true) => "vs_hd",
        (false, false) => "vs",
    };
    // At more samples a pixel, by a shader of its own (multisample.rs).
    let (device, hd) = (wgpu::Device::clone(b.device), b.hd);
    let (subgroups, rows, sun) = (b.subgroups(), light_rows(&device), b.card.sun);
    let many = move |samples| {
        let label = Some("map, multisampled");
        let source = shader_3d_many(subgroups, hd, sun, samples, rows);
        let source = wgpu::ShaderSource::Wgsl(source.into());
        crate::later::Device::new(&device)
            .create_shader_module(wgpu::ShaderModuleDescriptor { label, source })
    };
    Sampled::new(
        b.device,
        many,
        &crate::later::RenderPipelineDescriptor {
            label: Some(if lines { "triangle overlay" } else { "map" }),
            layout: Some(&b.layout("map", own)),
            vertex: crate::later::VertexState {
                module: shader,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<fio_app::mesh_table::Corner>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(crate::later::FragmentState {
                module: shader,
                entry_point: Some(&b.fs(if lines { "lines_fs" } else { "fs" })),
                compilation_options: Default::default(),
                // The colour; Advanced's surfaces' data for its resolve pass
                // (hd_post.rs).
                targets: &[
                    Some(b.format.into()),
                    Some(crate::hd_post::DATA_FORMAT.into()),
                ][..1 + usize::from(surfaces)],
            }),
            // Back faces culled, as Classic culls them (renderer.py): from
            // inside a marker box or a brush, its far side is not drawn.
            primitive: match lines {
                true => wgpu::PrimitiveState {
                    polygon_mode: wgpu::PolygonMode::Line,
                    ..Default::default()
                },
                false => wgpu::PrimitiveState {
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(!lines),
                depth_compare: Some(if lines {
                    wgpu::CompareFunction::LessEqual
                } else {
                    wgpu::CompareFunction::Less
                }),
                stencil: Default::default(),
                bias: if lines {
                    wgpu::DepthBiasState {
                        constant: -1,
                        slope_scale: -1.0,
                        clamp: 0.0,
                    }
                } else {
                    Default::default()
                },
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        },
    )
}

/// The lights' group outside a split frame: Classic's, or Advanced's (`hd`).
fn lights_of<'a>(
    classic: &'a wgpu::BindGroup,
    advanced: &'a Option<Box<advanced::Advanced>>,
    hd: bool,
) -> &'a wgpu::BindGroup {
    match advanced {
        Some(a) if hd => &a.light_bind,
        _ => classic,
    }
}

/// How a view's pass holds its depth.
#[derive(Clone, Copy)]
enum DepthUse {
    /// Tested and written (cleared with the colour, or loaded); stored at
    /// the end only with `keep` (it is read after).
    Write { keep: bool },
    /// Tested only, kept as it is, and sampled by the passes that read the
    /// frame (passes.rs): every pass after the first split.
    Read,
}

/// The 3D view's pass into `colour` and `depth`: cleared to `clear`, or
/// (`None`) going on with what they hold.
fn begin_view<'e>(
    enc: &'e mut wgpu::CommandEncoder,
    colour: &wgpu::TextureView,
    depth: Option<&wgpu::TextureView>,
    clear: Option<wgpu::Color>,
    depth_use: DepthUse,
) -> wgpu::RenderPass<'e> {
    let depth = depth.map(|d| wgpu::RenderPassDepthStencilAttachment {
        view: d,
        depth_ops: match depth_use {
            DepthUse::Write { keep } => Some(wgpu::Operations {
                load: if clear.is_some() {
                    wgpu::LoadOp::Clear(1.0)
                } else {
                    wgpu::LoadOp::Load
                },
                store: if keep {
                    wgpu::StoreOp::Store
                } else {
                    wgpu::StoreOp::Discard
                },
            }),
            DepthUse::Read => None,
        },
        stencil_ops: None,
    });
    enc.begin_counted(&wgpu::RenderPassDescriptor {
        label: Some("view"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: colour,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: depth,
        ..Default::default()
    })
}

/// Every view's group 0: its uniform and the 3D tables' rows.
fn view_binds(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    ubufs: &[wgpu::Buffer],
    rows: [&GpuPool; 2],
) -> Vec<wgpu::BindGroup> {
    let bind = |ub: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ub.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: rows[0].buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: rows[1].buf.as_entire_binding(),
                },
            ],
        })
    };
    ubufs.iter().map(bind).collect()
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size.max(4),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn hash_f32(h: &mut std::collections::hash_map::DefaultHasher, f: &[f32]) {
    for x in f {
        x.to_bits().hash(h);
    }
}

/// What went wrong on the card that no one asked about: noted by its
/// callbacks, whichever thread they come on.
#[derive(Default)]
pub struct Trouble {
    /// Advanced draws: a refusal then is noted instead of ending in a panic
    /// (`Gfx::show`).
    advanced: AtomicBool,
    any: AtomicBool,
    said: Mutex<Option<String>>,
}

impl Trouble {
    fn note(&self, said: String) {
        self.said
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert(said);
        self.any.store(true, Ordering::Release);
        // (What follows from it is no news, whoever draws.)
        self.advanced.store(true, Ordering::Release);
    }

    /// What there was, once there is any: the renderer is then to be made
    /// again (`App::graphics_again`).
    pub fn said(&self) -> Option<String> {
        self.any.load(Ordering::Acquire).then(|| {
            self.said
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .unwrap_or_default()
        })
    }
}

/// What a lost card is told as.
pub const LOST: &str = "the graphics card stopped answering";

/// There is nothing to draw with (`said`, for the log).
fn no_driver(said: &dyn std::fmt::Display) -> String {
    eprintln!("fio-app: {said}");
    "No graphics card or graphics driver that Fio can use was found. It draws with Vulkan, Direct3D 12, Metal or OpenGL.".into()
}

/// The graphics card, before anything is made on it.
#[derive(Clone)]
pub struct Card {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    trouble: Arc<Trouble>,
}

impl Card {
    /// The first adapter that can draw to `surface`, or the first of all.
    pub fn open(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Card, String> {
        Self::open_as(instance, surface, None)
    }

    /// `as_if`: as though the adapter had these limits and no optional
    /// features (tests: a weaker card).
    pub fn open_as(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        as_if: Option<&wgpu::Limits>,
    ) -> Result<Card, String> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: surface,
            ..Default::default()
        }))
        .map_err(|e| no_driver(&e))?;
        // Where the adapter has them: subgroups (Vulkan, DX12, Metal), with
        // which the 3D shaders walk their lights once per subgroup
        // (`shader_3d`); depth clamping, for a portal's aperture to be drawn
        // unclipped by the near plane (`GL_DEPTH_CLAMP`); triangles drawn as
        // lines, for the Wireframe display's models and terrain and the
        // Overlay display.
        let like = wgpu::Features::SUBGROUP
            | wgpu::Features::DEPTH_CLIP_CONTROL
            | wgpu::Features::POLYGON_MODE_LINE
            // (2 and 8 samples a pixel, where its formats have them.)
            | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        let has = as_if.map_or(adapter.features(), |_| wgpu::Features::empty());
        let limits = fio_app::card::asked(&as_if.map_or(adapter.limits(), |l| {
            l.clone().or_worse_values_from(&adapter.limits())
        }));
        if let Some(why) = fio_app::card::unmet(&fio_app::card::LEAST, &limits) {
            return Err(format!(
                "The graphics card {} is too small for Fio: {why}",
                adapter.get_info().name
            ));
        }
        let open = |required_features| {
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_features,
                required_limits: limits.clone(),
                ..Default::default()
            }))
        };
        // (Nothing asked for is more than the adapter says it has. A driver
        // that refuses all the same is asked again without the extras.)
        let (device, queue) = open(has & like)
            .or_else(|_| open(wgpu::Features::empty()))
            .map_err(|e| {
                eprintln!("fio-app: {e}");
                format!(
                    "The graphics card {} could not be started. A newer driver for it may help.",
                    adapter.get_info().name
                )
            })?;
        let trouble = Arc::new(Trouble::default());
        let noted = trouble.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            match noted.advanced.load(Ordering::Acquire) {
                true => noted.note(crate::later::plain(&e)),
                false => panic!("wgpu error: {e}"),
            }
        }));
        let noted = trouble.clone();
        device.set_device_lost_callback(move |_, said| {
            noted.note(match said.trim() {
                "" => LOST.into(),
                said => format!("{LOST} ({said})"),
            });
        });
        let card = fio_app::card::Fits::on(&device.limits());
        if let Some(less) = card.told() {
            eprintln!("fio-app: {less}");
        }
        // (A test's smaller card is not this computer's.)
        if as_if.is_none() {
            fio_app::quality::set_full_here(fio_app::card::full_unmet(&adapter, &device.limits()));
        }
        Ok(Card {
            instance,
            adapter,
            device,
            queue,
            trouble,
        })
    }

    /// `surface`, that of `window`, ready to be drawn to.
    pub fn configure(
        &self,
        surface: &wgpu::Surface<'_>,
        window: &Window,
    ) -> wgpu::SurfaceConfiguration {
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&self.adapter, size.width.max(1), size.height.max(1))
            .expect("surface config");
        // egui wants a gamma-space (non-sRGB) target.
        let caps = surface.get_capabilities(&self.adapter);
        if let Some(f) = caps.formats.iter().find(|f| !f.is_srgb()) {
            config.format = *f;
        }
        config.usage |= wgpu::TextureUsages::COPY_SRC;
        surface.configure(&self.device, &config);
        config
    }
}

impl Gfx {
    /// The card, and all that is drawn with, for `window`.
    pub fn new(window: Arc<Window>) -> Result<Self, String> {
        let instance = instance();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| no_driver(&e))?;
        let card = Card::open(instance, Some(&surface))?;
        let config = card.configure(&surface, &window);
        let mut g = Self::make(card);
        g.sit(surface, config);
        Ok(g)
    }

    /// The first card, with no window: its views are drawn, its frames refused.
    #[cfg(test)]
    pub fn windowless(width: u32, height: u32) -> Option<Self> {
        let mut g = Self::make(Card::open(instance(), None).ok()?);
        (g.config.width, g.config.height) = (width, height);
        g.later.make_all(4, |_| true);
        Some(g)
    }

    /// Its window's surface, configured, and what is made for it.
    pub fn sit(&mut self, surface: wgpu::Surface<'static>, config: wgpu::SurfaceConfiguration) {
        if config.format != self.config.format {
            self.egui = egui_wgpu::Renderer::new(
                &self.device,
                config.format,
                egui_wgpu::RendererOptions::default(),
            );
            // (Their textures were known to the other.)
            self.targets = std::array::from_fn(|_| None);
            self.make_views();
        }
        (self.surface, self.config) = (Some(surface), config);
    }

    /// Every view target has its egui texture id from the start, so the
    /// UI can place a view without the renderer (on the render thread);
    /// the frame resizes the target to what the UI asked for.
    fn make_views(&mut self) {
        for slot in 0..UI_VIEWS {
            self.view_texture(slot, 1, 1);
        }
    }

    /// All that Classic draws with, but for the window it is shown in
    /// ([`Gfx::sit`]): gfx_start.rs has it made before there is one, the
    /// tests have none.
    pub fn make(card: Card) -> Self {
        let Card {
            instance,
            adapter,
            device,
            queue,
            trouble,
        } = card;
        let queue = crate::uploads::Queue::new(&device, queue);
        let clouds = crate::hd_env::no_clouds(&device, &queue);
        let later = crate::later::Device::new(&device);

        // A view's uniform, then the faces' and the objects' rows the 3D
        // triangles are read through (mesh_table.rs).
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let rows = wgpu::BufferBindingType::Storage { read_only: true };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view"),
            entries: &[
                entry(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BufferBindingType::Uniform,
                ),
                entry(1, wgpu::ShaderStages::VERTEX, rows),
                entry(2, wgpu::ShaderStages::VERTEX, rows),
            ],
        });
        let faces = GpuPool::new(&device, wgpu::BufferUsages::STORAGE);
        let objects = GpuPool::new(&device, wgpu::BufferUsages::STORAGE);
        let mut ubufs = Vec::new();
        // The 3D view, the 2D views, then the portal and mirror views (3D).
        let u3d = 224u64 + (crate::hd_env::U_FLOATS * 4) as u64;
        let sizes = [u3d, 96, 96, 96, u3d]
            .into_iter()
            .chain(std::iter::repeat_n(u3d, MAX_PORTALS + MAX_MIRRORS + 1));
        for size in sizes {
            ubufs.push(buffer(&device, size, wgpu::BufferUsages::UNIFORM));
        }
        let binds = view_binds(&device, &bgl, &ubufs, [&faces, &objects]);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        // The 3D view also binds the brush textures (group 1).
        let tex_layout = TexArray::layout(&device);
        let textures = TexArray::new(&device, &tex_layout);
        // ... and the point lights (group 2), as many as the card binds.
        let lights_taken = light_rows(&device);
        let light_buf = buffer(
            &device,
            (lights_taken as usize * 128 * 96) as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        let card = fio_app::card::Fits::on(&device.limits());
        let light_layout = light_layout(&device, false, card.sun);
        let cluster_buf = buffer(&device, 64, wgpu::BufferUsages::STORAGE);
        let cookies = crate::cookies::Cookies::new(&device);
        let cull = Cull::new(&device);
        let shadows = crate::passes::shadows::Shadows::new(&later, &queue, card, &tex_layout);
        let frame_stand_in = {
            let tex =
                |format| make_tex(&device, 1, 1, format, wgpu::TextureUsages::TEXTURE_BINDING);
            FrameStandIn {
                colour: tex(SCENE_FORMAT),
                depth: tex(DEPTH_FORMAT),
                samp: device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("frame"),
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                }),
            }
        };
        let light_bind = light_bind_group(
            &device,
            &light_layout,
            &light_buf,
            &cluster_buf,
            &shadows,
            [&frame_stand_in.colour, &frame_stand_in.depth],
            &frame_stand_in.samp,
            None,
            card.sun,
            &cookies,
        );
        let prelude = shader_3d(
            device.features().contains(wgpu::Features::SUBGROUP),
            false,
            card.sun,
            lights_taken,
        );
        let shader = later.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("map"),
            source: wgpu::ShaderSource::Wgsl((prelude.clone() + crate::gui_gfx::GUI_WGSL).into()),
        });
        let shader2 = later.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("2d"),
            source: wgpu::ShaderSource::Wgsl(SHADER_2D.into()),
        });
        let build = crate::passes::Build {
            device: &later,
            queue: &queue,
            groups: [&bgl, &tex_layout, &light_layout],
            prelude: &prelude,
            hd: false,
            format: SCENE_FORMAT,
            depth_format: DEPTH_FORMAT,
            card,
        };
        let pipeline = world_pipe(&build, &shader, &[], false);
        let line_pipe = device
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE)
            .then(|| world_pipe(&build, &shader, &[], true));
        let tint_shader = later.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("classic tint"),
            source: wgpu::ShaderSource::Wgsl(TINT_SHADER.into()),
        });
        let tint_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("classic tint"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let tint_pipe = later.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("classic tint"),
            layout: Some(&tint_layout),
            vertex: crate::later::VertexState {
                module: &tint_shader,
                entry_point: Some("tint_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(crate::later::FragmentState {
                module: &tint_shader,
                entry_point: Some("tint_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Zero,
                            dst_factor: wgpu::BlendFactor::Constant,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Zero,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            // Over the whole frame: no depth test, no depth write.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let gui = crate::gui_gfx::GuiPass::new(&build, &shader);
        // The scene passes (passes.rs), built on the same groups and prelude.
        let passes = crate::passes::all(&build);
        let portal = crate::portal_gfx::PortalPass::new(&build);
        let mirror = crate::mirror_gfx::MirrorPass::new(&build);
        let blend = [Some(wgpu::ColorTargetState {
            format: SCENE_FORMAT,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pipe2 = |label: &str, vs: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            later.create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: crate::later::VertexState {
                    module: &shader2,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(crate::later::FragmentState {
                    module: &shader2,
                    entry_point: Some(if vs == "grid_vs" {
                        "grid_fs"
                    } else {
                        "colour_fs"
                    }),
                    compilation_options: Default::default(),
                    targets: &blend,
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let fill_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        let fill_pipe = pipe2(
            "fill2d",
            "fill_vs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 24,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &fill_attrs,
            })],
        );
        let seg_attrs =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32];
        let seg_pipe = pipe2(
            "seg2d",
            "seg_vs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 36,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &seg_attrs,
            })],
        );
        let grid_pipe = pipe2("grid2d", "grid_vs", &[]);
        let marks = crate::marks_gfx::Marks2D::new(&later, [&bgl, &tex_layout], SCENE_FORMAT);
        // As nearly every window is; else `sit` sees to it.
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Bgra8Unorm,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
            color_space: Default::default(),
        };
        let memory = fio_app::gpu_memory::Meter::new(&device, &adapter.get_info());
        let egui = egui_wgpu::Renderer::new(
            &device,
            config.format,
            egui_wgpu::RendererOptions::default(),
        );
        let vtx = wgpu::BufferUsages::VERTEX;
        let tris = GpuPool::new(&device, vtx);
        let fills = std::array::from_fn(|_| GpuPool::new(&device, vtx));
        let segs = std::array::from_fn(|_| GpuPool::new(&device, vtx));
        let overlay = std::array::from_fn(|_| GpuPool::new(&device, vtx));
        let mut g = Self {
            marks,
            passes,
            surface: None,
            panels: Vec::new(),
            instance,
            adapter_info: adapter.get_info(),
            adapter,
            device,
            later,
            queue,
            config,
            egui,
            grey: None,
            pipeline,
            advanced: None,
            wanted: Default::default(),
            news: None,
            hd_set: Default::default(),
            trouble,
            lost_to_advanced: false,
            fault: Self::fault_asked(),
            gui,
            hd_preset: Default::default(),
            card,
            preset_asked: Default::default(),
            graphics: Default::default(),
            antialias: Default::default(),
            edge_filter_own: false,
            edge_filter: None,
            resolvers: [None, None],
            no_reflections: false,
            presented: None,
            started: std::time::Instant::now(),
            clock: 0.0,
            lighting: Default::default(),
            hd_exposure: fio_app::hd::classic_exposure(),
            hd_base_exposure: fio_app::hd::classic_exposure(),
            view_base_exposure: fio_app::hd::classic_exposure(),
            cookies,
            hd_outdoor_exposure: 1.0,
            hd_sky: Default::default(),
            caster_boxes: Vec::new(),
            caster_boxes_seen: None,
            env_scene_seen: None,
            last_cam: [0.0; 3],
            last_look: None,
            look: Default::default(),
            look_seen: None,
            clouds,
            tint_pipe,
            fill_pipe,
            seg_pipe,
            grid_pipe,
            ubufs,
            binds,
            view_layout: bgl,
            tris,
            faces,
            objects,
            fills,
            segs,
            overlay,
            targets: std::array::from_fn(|_| None),
            portal,
            portal_rows: Vec::new(),
            portal_rows_seen: None,
            portals_shown: Default::default(),
            portal_views: Vec::new(),
            portal_second: 0,
            mirror_second: 0,
            portal_lists: [None; MAX_PORTALS],
            mirror,
            mirrors: Vec::new(),
            mirror_nodes: Vec::new(),
            view_part: None,
            mirrors_seen: None,
            lens_drops: Default::default(),
            lens: None,
            mirror_slots: [0; MAX_MIRRORS],
            probes: Default::default(),
            pending: Default::default(),
            tex_layout,
            textures,
            light_buf,
            light_bind,
            light_version: 0,
            frame_stand_in,
            shadows,
            shadow_bind_seen: 0,
            lights_seen: None,
            fx_lights_seen: None,
            own_sun_seen: false,
            gain_seen: 1.0,
            reach_seen: None,
            grid_memory: Default::default(),
            light_count: 0,
            water_time: 0.0,
            sky_time: 0.0,
            water_started: std::time::Instant::now(),
            light_layout,
            grid_params: fio_app::lightgrid::LightGrid::default().params(),
            cull,
            cluster_buf,
            // Classic's far plane is the view distance (fog is full by then).
            fog: Default::default(),
            fog_second: None,
            hide_nodraw: false,
            display: Display::default(),
            line_pipe,
            playing: false,
            uploaded_last: 0,
            views_drawn_last: 0,
            view_work: ViewWork::default(),
            light_rows: Vec::new(),
            lamps: Vec::new(),
            lights_taken,
            memory,
            figures: Default::default(),
        };
        g.make_views();
        g
    }

    fn configure(&self) {
        if let Some(s) = &self.surface {
            s.configure(&self.device, &self.config);
        }
    }

    /// The egui texture of each view target (0: 3D; 1..=3: the 2D views;
    /// [`SECOND_SLOT`]).
    pub fn view_ids(&self) -> [egui::TextureId; UI_VIEWS] {
        std::array::from_fn(|i| self.targets[i].as_ref().expect("made in new").id)
    }

    /// Make ready to draw into a panel's own window; false if this card
    /// cannot.
    pub fn add_panel(&mut self, id: fio_app::docks::DockId, window: Arc<Window>) -> bool {
        let size = window.inner_size();
        let Ok(surface) = self.instance.create_surface(window) else {
            return false;
        };
        let caps = surface.get_capabilities(&self.adapter);
        // The interface's pipeline is made for one format.
        if !caps.formats.contains(&self.config.format) {
            return false;
        }
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            width: size.width.max(1),
            height: size.height.max(1),
            // Fio's window waits for its screen; a second wait would hold it up.
            present_mode: wgpu::PresentMode::AutoNoVsync,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
            ..self.config.clone()
        };
        surface.configure(&self.device, &config);
        self.remove_panel(id);
        self.panels.push(PanelSurface {
            id,
            surface,
            config,
        });
        true
    }

    pub fn remove_panel(&mut self, id: fio_app::docks::DockId) {
        self.panels.retain(|p| p.id != id);
    }

    /// The panels' windows, after the views they show have been drawn.
    fn draw_panels(&mut self, frames: &[PanelFrame]) {
        for f in frames {
            self.take_textures(&f.textures);
            let Some(p) = self.panels.iter_mut().find(|p| p.id == f.id) else {
                continue;
            };
            if (p.config.width, p.config.height) != f.size {
                (p.config.width, p.config.height) = f.size;
                p.surface.configure(&self.device, &p.config);
            }
            let mut got = None;
            for _ in 0..2 {
                match p.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(t)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                        got = Some(t);
                        break;
                    }
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                        p.surface.configure(&self.device, &p.config)
                    }
                    _ => break,
                }
            }
            let Some(frame) = got else { continue };
            let sd = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [p.config.width, p.config.height],
                pixels_per_point: f.ppp,
            };
            let mut enc = self.device.create_command_encoder(&Default::default());
            let user = self
                .egui
                .update_buffers(&self.device, &self.queue, &mut enc, &f.prims, &sd);
            let view = frame.texture.create_view(&Default::default());
            {
                let pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                    label: Some("panel"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(CLASSIC_BG),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                drawn::draw_ui(
                    &self.egui,
                    &mut pass.forget_lifetime(),
                    &f.prims,
                    &sd,
                    self.figures.asked(),
                );
            }
            self.queue.submit(user.into_iter().chain([enc.finish()]));
            self.queue.present(frame);
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.configure();
    }

    /// `[Display] vsync`: wait for the display's refresh or not, from the
    /// next frame.
    pub fn set_vsync(&mut self, on: bool) {
        let mode = if on {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.configure();
        }
    }

    /// Upload what the scene changed since the last call (nothing on an
    /// idle frame).
    /// Take what the GUI screens changed (gui_screens.rs).
    pub fn apply_gui(&mut self, screens: &mut fio_app::gui_screens::GuiScreens) {
        self.gui.apply(&self.device, &self.queue, screens);
    }

    pub fn apply(&mut self, scene: &mut Scene) {
        let _stage = fio_prof::tally::within("uploads and lights");
        let before = drawn::now();
        // (While Advanced is being made, or some of it still is.)
        if self.settling() {
            self.settle(scene.terrain.enabled());
        }
        self.clock = fio_app::clock::since(self.started);
        if self.no_reflections != scene.no_reflections {
            self.no_reflections = scene.no_reflections;
            self.draw_again();
        }
        // Play's portals (copied when a row changed).
        if self.portal_rows_seen != Some(scene.portals_version) {
            self.portal_rows_seen = Some(scene.portals_version);
            self.portal_rows.clone_from(&scene.portals);
        }
        self.portal_views.clone_from(&scene.sprites.portal_views);
        self.portal_second = scene.sprites.portal_second;
        // Those the last frame drew, for the light their rims give.
        if scene.eye2.is_none() {
            self.portals_shown[1].clear();
        }
        scene.portals_in_view.clear();
        (scene.portals_in_view).extend(self.portals_shown.iter().flatten());
        // The mirrors in reach (copied when one changed).
        if self.mirrors_seen != Some(scene.mirrors.version) {
            self.mirrors_seen = Some(scene.mirrors.version);
            self.mirrors.clone_from(&scene.mirrors.near);
            self.mirror_nodes.clone_from(&scene.mirrors.nodes);
            self.mirror_second = scene.mirrors.second;
            self.mirror
                .upload(&self.device, &self.queue, &self.mirrors, &self.mirror_nodes);
        }
        scene.sync_caustics();
        self.sky_time = scene.sky_time;
        scene.want_clouds(self.wanted == fio_app::quality::Lighting::Full);
        if let Some(noise) = scene.sky.noise.take(scene.sky.panoramas.wait) {
            self.clouds = crate::hd_env::cloud_noise(&self.device, &self.queue, &noise);
            if let Some(a) = &mut self.advanced {
                a.env.set_clouds(self.clouds.clone());
                self.rebind_lights();
            }
        }
        let (d, q) = (&self.device, &self.queue);
        let p = &mut scene.pools;
        let mut n = self.tris.sync(d, q, &mut p.tris);
        n += self.faces.sync(d, q, &mut p.faces) + self.objects.sync(d, q, &mut p.objects);
        if self.faces.moved || self.objects.moved {
            self.binds = view_binds(
                d,
                &self.view_layout,
                &self.ubufs,
                [&self.faces, &self.objects],
            );
        }
        let mut changed = p.take_turned();
        changed.extend_from_slice(&self.tris.changed);
        n += self.cull.sync(d, q, p.tables(), &changed);
        if let Some(t) = scene.textures.as_mut() {
            // Pixels decoded in the background since the last frame.
            t.poll();
            if self.lighting == fio_app::quality::Lighting::Full {
                match self.graphics.on(Knob::MaterialMaps) {
                    true => t.share_with_maps(),
                    false => t.maps_use = (0, 0),
                }
            }
            n += self.textures.sync(d, q, &self.tex_layout, t);
            // Advanced's material maps: resolved and uploaded only while it
            // draws.
            if let Some(a) = self
                .advanced
                .as_mut()
                .filter(|_| self.lighting == fio_app::quality::Lighting::Full)
            {
                n += match self.graphics.on(Knob::MaterialMaps) {
                    true => a.materials.sync(d, q, t),
                    false => a.materials.write_tables(d, q),
                };
            }
        }
        scene.cut_out();
        let p = &mut scene.pools;
        // The 3D view's finish, copied when it changed (the map's HD look,
        // or a sky cycle's moment in Play): the exposure follows its EV.
        if self.look_seen != Some(scene.look_version) {
            self.look_seen = Some(scene.look_version);
            self.look = scene.look;
            self.hd_exposure =
                fio_app::hd::final_exposure(self.hd_base_exposure, self.look.exposure_ev);
        }
        // The lights, packed only when one changed: MAX_LIGHTS enabled ones
        // in slot order, the nearest when there are more. The Effects', the
        // rockets' and the screens' have a quarter of the places at most.
        let others = scene.effects.lights.len()
            + scene.sprites.rocket_lights.len()
            + scene.caustics.lights.len()
            + scene.aux_lights.rows.len()
            + scene.portal_lights.rims.len()
            + scene.muzzle_lights.rows.len();
        let eyes = [self.last_cam, scene.eye2.unwrap_or(self.last_cam)];
        let look = self.last_look.filter(|_| scene.eye2.is_none());
        let asked = self.graphics.get(Knob::LightsAtOnce) as usize;
        let most = (self.lights_taken as usize * 128).min(asked);
        if (scene.lights).choose(eyes, look, most - others.min(most / 4)) {
            scene.lights_version += 1;
        }
        if !scene.see_through.water.is_empty() {
            self.water_time = fio_app::clock::since(self.water_started) as f32;
        }
        // (Bound again below: the device is borrowed here.)
        let mut grown = false;
        let rockets = &scene.sprites.rocket_lights;
        // What the water casts: lights that are no entity's, after the rest.
        let caustics = &scene.caustics.lights;
        let aux = &scene.aux_lights;
        let fx_seen = (
            scene.effects.lights_version,
            (
                scene.effects.lamps_version,
                aux.lamps_version,
                scene.portal_lights.version,
            ),
            (
                scene.sprites.rocket_lights_version,
                aux.version,
                scene.caustics.version,
            ),
            (rockets.len(), scene.muzzle_lights.version),
        );
        let own_sun = self.own_sun(true);
        let sun_changed = std::mem::replace(&mut self.own_sun_seen, own_sun) != own_sun;
        let gain = self.classic_gain();
        let gain_changed = std::mem::replace(&mut self.gain_seen, gain) != gain;
        if sun_changed
            || gain_changed
            || self.lights_seen != Some(scene.lights_version)
            || self.fx_lights_seen != Some(fx_seen)
        {
            // A rocket's light is a lamp while it flies (Python's session
            // Light thing is a row of `light_slots`).
            let lamps_moved = sun_changed
                || self.lights_seen != Some(scene.lights_version)
                || self
                    .fx_lights_seen
                    .map(|f| (f.1 .0, f.1 .1, f.2 .2, f.3 .0))
                    != Some((fx_seen.1 .0, fx_seen.1 .1, fx_seen.2 .2, fx_seen.3 .0));
            self.lights_seen = Some(scene.lights_version);
            self.fx_lights_seen = Some(fx_seen);
            // The entities' lights and the Effects' in slot order (an
            // Effect's light is its thing slot's row, as in the entity
            // table's light list): as many as are packed.
            let own: Vec<_> = scene
                .lights
                .with(&scene.effects.lights)
                .take(most)
                .collect();
            let mut rows: Vec<&[f32; 16]> = own.iter().map(|l| &l.row).collect();
            // The armed projectiles' lights: session things, after the map's.
            rows.extend(rockets.iter());
            // Then the emissive brushes' and the screens' (aux_lights.rs), the
            // only ones whose source has a size; between them the light the
            // water casts.
            let mut sizes = vec![0.0; rows.len()];
            let (brushes, screens) = aux.rows.split_at(aux.brushes);
            let (brush_sizes, screen_sizes) = aux.sizes.split_at(aux.brushes);
            rows.extend(brushes);
            sizes.extend(brush_sizes);
            rows.extend(caustics);
            sizes.resize(rows.len(), 0.0);
            rows.extend(screens);
            sizes.extend(screen_sizes);
            // And the portals' rims (portal_lights.rs).
            rows.extend(&scene.portal_lights.rims);
            // And the shots' (muzzle_lights.rs).
            rows.extend(&scene.muzzle_lights.rows);
            sizes.resize(rows.len(), 0.0);
            sizes.resize(rows.len(), 0.0);
            let packed: Vec<f32> = rows
                .iter()
                .take(most)
                .flat_map(|r| r.iter())
                .copied()
                .collect();
            self.light_count = packed.len() / 16;
            self.lamps = own.iter().map(|l| l.lamp).collect();
            if lamps_moved {
                // Advanced's indoor exposure, from every lamp of the map
                // (`_env_lamps`: the light table's slots, the Effects' kept
                // while their number and reach stand) and its ambient. (Not
                // by a portal's light, which comes and goes with the view,
                // nor by a lamp that stands in for the sun beside the sun.)
                let own = |r: &&[f32; 16]| !fio_app::portal_lights::is_portal(r);
                let shines = |l: &&fio_app::light_table::Light| {
                    !(own_sun && scene.sun_lamps.contains(&l.slot))
                };
                let lamps = scene.lights.iter().filter(shines).map(|l| &l.row);
                let lamps = lamps.filter(own).map(|r| {
                    let c = [r[4], r[5], r[6]].map(|v| (v.max(0.0) as f64).powf(2.2));
                    (r[3] as f64, r[7] as f64, c)
                });
                let lamps = lamps.chain(scene.effects.lamps.iter().copied()).chain(
                    rockets.iter().chain(&aux.rows).chain(caustics).map(|r| {
                        let c = [r[4], r[5], r[6]].map(|v| (v.max(0.0) as f64).powf(2.2));
                        (r[3] as f64, r[7] as f64, c)
                    }),
                );
                let ambient = [0.1; 3];
                self.hd_base_exposure = fio_app::hd::indoor_exposure(fio_app::hd::indoor_light(
                    ambient,
                    fio_app::hd::lamp_light(lamps),
                ));
                self.hd_exposure =
                    fio_app::hd::final_exposure(self.hd_base_exposure, self.look.exposure_ev);
            }
            // The light grid, from the same rows: made again only when a
            // light's reach changed.
            let reach: Vec<_> = packed
                .chunks_exact(16)
                .map(|r| fio_app::lightgrid::reach_of(r.try_into().expect("16 floats")))
                .collect();
            if self.reach_seen.as_ref() != Some(&reach) {
                let began = std::time::Instant::now();
                let grid =
                    fio_app::lightgrid::LightGrid::build_again(&reach, &mut self.grid_memory);
                // `FIO_LIGHT_GRID_TELL=1`: what a fragment has to walk.
                if std::env::var_os("FIO_LIGHT_GRID_TELL").is_some() {
                    let (cells, listed) = (grid.masks.len(), grid.listed());
                    eprintln!(
                        "light grid: {} lights listed {listed} times in {cells} cells ({:.2} a cell), made in {:.2} ms",
                        reach.len(),
                        listed as f64 / cells as f64,
                        began.elapsed().as_secs_f64() * 1e3,
                    );
                }
                self.reach_seen = Some(reach);
                self.grid_params = grid.params();
                // (A card that takes one row of lights has that row of each cell.)
                let rows = self.lights_taken as usize * 4;
                let words: Vec<u32> = (grid.masks.iter())
                    .flat_map(|m| m[..rows].iter().copied())
                    .collect();
                let data: &[u8] = bytemuck::cast_slice(&words);
                if data.len() as u64 > self.cluster_buf.size() {
                    self.cluster_buf = buffer(
                        d,
                        (data.len() as u64).next_power_of_two(),
                        wgpu::BufferUsages::STORAGE,
                    );
                    grown = true;
                }
                q.write_buffer(&self.cluster_buf, 0, data);
                n += data.len();
            }
            if !packed.is_empty() {
                let rows: Vec<f32> = packed
                    .chunks_exact(16)
                    .zip(&sizes)
                    .flat_map(|(r, size)| {
                        let mut row = gpu_light_row(r.try_into().expect("16 floats"), *size);
                        // (Classic's strength; Advanced has its light apart.)
                        row[3] *= gain;
                        if row[11] >= 1.0 && !self.graphics.on(Knob::Cookies) {
                            row[11] = 0.0;
                        }
                        row
                    })
                    .collect();
                q.write_buffer(&self.light_buf, 0, bytemuck::cast_slice(&rows));
                n += rows.len() * 4;
            }
            self.light_rows = packed;
        }
        for v in 0..3 {
            n += self.fills[v].sync(d, q, &mut p.fills[v]);
            n += self.segs[v].sync(d, q, &mut p.segs[v]);
            n += self.overlay[v].sync(d, q, &mut p.overlay[v]);
        }
        self.probes.ready = !scene.arriving();
        // (Five views and a picture each: in Classic only water shows them.)
        self.probes.wanted = self.lighting == fio_app::quality::Lighting::Full
            || !scene.see_through.water.is_empty();
        let probes = if self.graphics.on(Knob::Probes) {
            &scene.probes[..]
        } else {
            &[]
        };
        self.probes.sync(d, probes, self.playing, scene.epoch);
        n += self.marks.sync(d, q, &mut scene.marks);
        let advanced = self.lighting == fio_app::quality::Lighting::Full;
        let mut s = crate::passes::Sync {
            device: d,
            queue: q,
            scene,
            materials: self.advanced.as_ref().map(|a| &a.materials),
            advanced,
            probes: &self.probes,
            clouds: &self.clouds,
            uploaded: 0,
        };
        for pass in &mut self.passes {
            fio_prof::scope!(pass.name());
            pass.sync(&mut s);
        }
        {
            use crate::passes::ScenePass;
            fio_prof::scope!("shadow maps");
            let _stage = fio_prof::tally::within("shadow maps");
            // The sun casts its shadow map (`_env_sun_shadows`).
            // (Not one that has gone out: its night costs no map.)
            let sun = self.look.sun.filter(|_| {
                self.own_sun(advanced)
                    && self.look.shadow_strength > 0.0
                    && self.hd_preset.shadow_size > 0
            });
            if sun.is_some() && self.shadows.sun.is_none() {
                let map = crate::passes::sun_map::SunMap::new(&self.later, q, &self.tex_layout);
                self.shadows.sun_map(Some(map));
            }
            let want = sun.map(|s| crate::passes::sun_map::SunWant {
                dir: s.dir,
                size: self.hd_preset.shadow_size,
            });
            self.shadows.set_sun(want, self.playing);
            self.shadows.sync(&mut s);
        }
        // The Lights' cookie images, loaded as they first appear.
        let cookies_grown = {
            fio_prof::scope!("light cookies");
            let _stage = fio_prof::tally::within("light cookies");
            let scene = &mut *s.scene;
            let textures = &mut scene.textures;
            let paths = if self.graphics.on(Knob::Cookies) {
                &scene.cookies[..]
            } else {
                &[]
            };
            self.cookies.sync(d, q, paths, |p| {
                textures.as_mut().and_then(|t| t.asset_bytes(p))
            })
        };
        n += s.uploaded;
        self.uploaded_last += n;
        if cookies_grown || grown {
            self.rebind_lights();
        }
        if self.lighting == fio_app::quality::Lighting::Full {
            self.sync_env(scene);
        }
        self.figures.before_view(drawn::now().since(before));
    }

    /// Advanced's environment (hd_env.rs): the map and ambient of this
    /// frame's sky, every caster's box (the openness) and the sky light
    /// volume when the scene or the sky changed.
    fn sync_env(&mut self, scene: &Scene) {
        let _stage = fio_prof::tally::within("sky light");
        let Some(adv) = self.advanced.as_mut() else {
            return;
        };
        let env = &mut adv.env;
        self.hd_sky = crate::hd_env::HdEnv::sky(&self.look, &scene.sky);
        let ambient = self.fog.ambient.map(f64::from);
        env.sync_map(
            &self.device,
            &self.queue,
            self.sky_time,
            self.last_cam,
            &self.look,
            &scene.sky,
            ambient,
        );
        // Every caster's box, by slot: the changed ones'.
        let slot_box = |slot: u32| {
            scene
                .shadow_caster(slot)
                .map(|c| (c.lo.map(f64::from), c.hi.map(f64::from)))
        };
        let casters = &scene.caster_changes;
        match self
            .caster_boxes_seen
            .replace(casters.version())
            .and_then(|v| casters.since(v))
        {
            Some(slots) => {
                // (A cable is too thin to keep any sky out.)
                for &slot in slots.iter().filter(|s| **s & CABLE_CASTER == 0) {
                    let i = slot as usize;
                    self.caster_boxes
                        .resize(self.caster_boxes.len().max(i + 1), None);
                    self.caster_boxes[i] = slot_box(slot);
                }
            }
            None => {
                self.caster_boxes.clear();
                let casters = scene.shadow_casters();
                for (slot, _) in casters.filter(|(s, _)| s & CABLE_CASTER == 0) {
                    self.caster_boxes.resize(slot as usize, None);
                    self.caster_boxes.push(slot_box(slot));
                }
            }
        }
        // The sky light's volume is of those that stand still.
        let mut rebind = false;
        // The console's `radiosity`: the light the surfaces give back.
        let bounces = scene
            .radiosity()
            .then(|| (fio_app::radiosity::BOUNCES, env.bounce_sun(&self.look)));
        let key = (scene.standing_version, self.hd_sky, bounces);
        let fresh = self.env_scene_seen != Some(key);
        if fresh {
            self.env_scene_seen = Some(key);
        }
        let surfaces = || {
            let means = scene.textures.as_ref().map(|t| t.means().to_vec());
            (
                scene.standing_skins().map(|s| s.cloned()).collect(),
                means.unwrap_or_default(),
            )
        };
        let bounce = bounces.map(|bounces| crate::hd_env::Bounce {
            bounces,
            surfaces: &surfaces,
        });
        let came = scene.textures.as_ref().is_some_and(|t| env.colours_came(t));
        if (fresh || came || env.pending || env.window_moved(self.last_cam))
            && env.sync_volume(
                &self.device,
                &self.queue,
                self.hd_sky,
                scene.standing_shadow_casters(),
                bounce,
                self.last_cam,
                self.clock,
            )
        {
            rebind = true;
        }
        let outdoor = fio_app::hd::outdoor_exposure(env.outdoor_light(
            &self.look,
            ambient,
            scene.terrain.enabled(),
        ));
        self.hd_outdoor_exposure = outdoor;
        if rebind {
            self.rebind_lights();
        }
    }

    /// Advanced's exposure for the 3D view at `eye` (`_env_update_exposure`):
    /// indoors the lamps'; under a sky between that and the sky's by the
    /// view's openness, eased.
    fn view_exposure(&mut self, eye: [f64; 3]) {
        self.last_cam = eye;
        let Some(adv) = self.advanced.as_mut() else {
            return;
        };
        let base = if self.hd_sky == fio_app::hd::Sky::None {
            self.hd_base_exposure
        } else {
            let boxes = &self.caster_boxes;
            let open = adv.env.openness(
                self.hd_sky,
                || {
                    fio_prof::tally::rows(boxes.len());
                    boxes.iter().flatten().copied().collect()
                },
                eye,
                self.clock,
            );
            fio_app::hd::open_exposure(self.hd_base_exposure, self.hd_outdoor_exposure, open)
        };
        self.view_base_exposure = base;
        self.hd_exposure = fio_app::hd::final_exposure(base, self.look.exposure_ev);
    }

    /// The camera has been put somewhere else (`--shot`): nothing eases from
    /// what it saw before.
    pub(crate) fn look_afresh(&mut self) {
        if let Some(a) = self.advanced.as_mut() {
            a.env.look_afresh();
        }
    }

    /// Whether a view (`hd`: Advanced's) has a sun of its own that shines.
    /// (Classic's never without its shadows: it would shine through roofs.)
    fn own_sun(&self, hd: bool) -> bool {
        let shines = |s: &fio_app::hd::Sun| s.rgb.iter().any(|v| *v > 0.0);
        let classic = self.card.sun
            && self.look.classic_sun > 0.0
            && self.shadows.enabled()
            && self.hd_preset.shadow_size > 0;
        (hd || classic) && self.look.sun.as_ref().is_some_and(shines)
    }

    /// How much brighter than usual Classic's lights are, for the map's
    /// brightness (`Look::classic_gain`).
    fn classic_gain(&self) -> f32 {
        if self.shows_hd() {
            1.0
        } else {
            self.look.classic_gain()
        }
    }

    /// The fog and the ambient light as a view is given them.
    fn shown_fog(&self) -> fio_app::view_distance::FogUniform {
        self.fog.brighter(self.classic_gain())
    }

    /// Whether the 3D view is Advanced's: its Wireframe, Solid Lit and
    /// Overlay are Classic's (`render_scene`: `environment and not look`).
    fn shows_hd(&self) -> bool {
        self.lighting == fio_app::quality::Lighting::Full && self.display == Display::Textured
    }

    /// Whether Advanced's frame is still changing on its own (the exposure
    /// easing toward the view's openness, the sky light following the view).
    pub fn animating(&self) -> bool {
        let env = self
            .advanced
            .as_ref()
            .map(|a| &a.env)
            .filter(|_| self.lighting == fio_app::quality::Lighting::Full);
        self.shadows.pending()
            || env.is_some_and(|e| e.easing() || e.pending || e.window_moved(self.last_cam))
    }

    /// The egui texture view target `slot` renders into, sized `w`x`h`
    /// pixels (0: the 3D view, with depth; 1..=3: the 2D views).
    pub fn view_texture(&mut self, slot: usize, w: u32, h: u32) -> egui::TextureId {
        // (No wider than the card's pictures: egui stretches it.)
        let most = self.device.limits().max_texture_dimension_2d;
        let (w, h) = (w.clamp(1, most), h.clamp(1, most));
        if let Some(t) = &self.targets[slot] {
            if t.size == [w, h] {
                return t.id;
            }
        }
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let view = make_tex(&self.device, w, h, SCENE_FORMAT, usage);
        let depth = is_3d(slot).then(|| {
            make_tex(
                &self.device,
                w,
                h,
                DEPTH_FORMAT,
                // TEXTURE_BINDING: the passes that read the frame (passes.rs),
                // Advanced's occlusion, reflections and shafts read it.
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
        });
        // 2D views map texels 1:1 to screen pixels: nearest keeps lines crisp.
        let filter = if is_3d(slot) {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        };
        let id = match &self.targets[slot] {
            Some(t) => {
                self.egui
                    .update_egui_texture_from_wgpu_texture(&self.device, &view, filter, t.id);
                t.id
            }
            None => self
                .egui
                .register_native_texture(&self.device, &view, filter),
        };
        self.targets[slot] = Some(Target {
            size: [w, h],
            view,
            depth,
            id,
            drawn: None,
            hd: None,
            edge: None,
            multi: None,
            colour_copy: None,
            frame_bind: None,
        });
        id
    }

    /// `[Renderer] shadows_enabled` and Shadow quality (`Knob::ShadowSize`).
    pub fn set_shadows(&mut self, enabled: bool, size: u32) {
        self.shadows.set_settings(enabled, size);
    }

    pub fn shadows_enabled(&self) -> bool {
        self.shadows.enabled()
    }

    /// The console's `r_shadows`: the switch alone, the map size kept.
    pub fn toggle_shadows(&mut self, enabled: bool) {
        let size = self.shadows.default_size();
        self.shadows.set_settings(enabled, size);
    }

    /// The surfaces' anisotropy ([`fio_app::settings::surface_anisotropy`]):
    /// a new sampler only on a change.
    pub fn set_anisotropy(&mut self, setting: u16) {
        let a = fio_app::settings::surface_anisotropy(setting);
        let t = &mut self.textures;
        if t.anisotropy != a {
            t.anisotropy = a;
            t.sampler = TexArray::sampler(&self.device, a);
            t.bind = TexArray::bind_group(
                &self.device,
                &self.tex_layout,
                &t.buckets.of,
                &t.placeholder,
                &t.sampler,
                &t.map,
            );
            // The 3D view is drawn again with it.
            self.draw_again();
        }
    }

    pub fn lighting(&self) -> fio_app::quality::Lighting {
        self.lighting
    }

    /// Bytes allocated for the brush textures and for their material maps.
    pub fn texture_bytes(&self) -> [u64; 2] {
        let maps = self
            .advanced
            .as_ref()
            .map_or(0, |a| a.materials.allocated());
        [self.textures.buckets.bytes(1), maps]
    }

    /// What Advanced switches on (`hd_graphics.HD_HIGH`, or `--hd-preset`'s
    /// values for this run): the 3D view is drawn again with it.
    pub fn set_hd_preset(&mut self, p: fio_app::hd::HdPreset) {
        self.preset_asked = p;
        let p = self.graphics.limit(p);
        if self.hd_preset != p {
            self.hd_preset = p;
            self.draw_again();
        }
    }

    /// Whether the pipeline of shader `name` is of a feature that is off.
    pub fn leaves_out(&self, name: &str) -> bool {
        self.graphics.leaves_out(name)
    }

    /// Settings > Advanced's rows, when they were read or changed: what is
    /// off gives back what it held, and all is drawn again.
    pub fn set_graphics(&mut self, g: Graphics) {
        let own = g.get(Knob::Antialiasing) == 1.0;
        if self.edge_filter_own != own {
            self.edge_filter_own = own;
            self.free_antialias();
            self.draw_again();
        }
        let was = std::mem::replace(&mut self.graphics, g);
        if was == g {
            return;
        }
        self.set_hd_preset(self.preset_asked);
        let limits = |g: &Graphics| {
            [Knob::ShadowLimit, Knob::ShadowLamps, Knob::ShadowEdges].map(|k| g.get(k))
        };
        let [size, lamps, edges] = limits(&g);
        if limits(&was) != [size, lamps, edges] {
            self.shadows.set_limits(size as u32, lamps as usize, edges);
        }
        if !g.on(Knob::MaterialMaps) {
            if let Some(a) = &mut self.advanced {
                a.materials.let_go(&self.device);
            }
        }
        if !g.on(Knob::Cookies) {
            self.cookies = crate::cookies::Cookies::new(&self.device);
        }
        if !g.on(Knob::LensWater) {
            self.lens = None;
        }
        self.probes.set_face_size(g.get(Knob::ProbeSize) as u32);
        // (The lamps' patterns are in their rows.)
        self.lights_seen = None;
        self.rebind_lights();
        // The frames' own targets, with what is now drawn into them.
        let keep = g.get(Knob::Mirrors) as usize;
        for (slot, target) in self.targets.iter_mut().enumerate() {
            let spare = (MIRROR_SLOT + keep..PROBE_SLOT).contains(&slot)
                || (slot == PROBE_SLOT && !g.on(Knob::Probes));
            if spare {
                *target = None;
            } else if let Some(t) = target {
                (t.hd, t.colour_copy, t.frame_bind) = (None, None, None);
            }
        }
        self.draw_again();
    }

    /// The console's `antialiasing`: as asked, or the next lower one the
    /// graphics card can draw, which it returns.
    pub fn set_antialias(
        &mut self,
        a: fio_app::antialias::Antialias,
    ) -> fio_app::antialias::Antialias {
        let formats = [
            SCENE_FORMAT,
            HDR_FORMAT,
            crate::hd_post::DATA_FORMAT,
            DEPTH_FORMAT,
        ];
        let a =
            a.within(|n| crate::multisample::can_draw(&self.adapter, &self.device, &formats, n));
        if self.antialias != a {
            self.antialias = a;
            self.free_antialias();
            self.draw_again();
        }
        a
    }

    /// Let go of what one way of smoothing edges needed: the next frame
    /// makes what it needs itself.
    fn free_antialias(&mut self) {
        self.edge_filter = None;
        self.resolvers = [None, None];
        for t in self.targets.iter_mut().flatten() {
            (t.edge, t.multi) = (None, None);
        }
        self.pipeline.free();
        self.line_pipe.iter_mut().for_each(Sampled::free);
        if let Some(a) = &mut self.advanced {
            a.pipeline.free();
            a.line_pipe.iter_mut().for_each(Sampled::free);
        }
        self.portal.free_samples();
        self.mirror.free_samples();
        for p in &mut self.passes {
            p.free_samples();
        }
    }

    /// `--bench`: render the 3D view offscreen at `w`x`h` from each camera,
    /// waiting for the GPU after each, and return each frame's time in ms
    /// (encode, submit and GPU work). With `shot`, the last frame is read
    /// back too, to check an optimisation leaves the pixels as they were.
    pub fn bench_3d(
        &mut self,
        cams: &[Camera],
        w: u32,
        h: u32,
        shot: bool,
    ) -> (Vec<f64>, Option<Capture>) {
        self.view_texture(0, w, h);
        let mut times = Vec::with_capacity(cams.len());
        for (i, cam) in cams.iter().enumerate() {
            let t0 = std::time::Instant::now();
            let mut enc = self.device.create_command_encoder(&Default::default());
            // Never skipped as unchanged.
            self.draw_again();
            self.draw_views(&mut enc, &[ViewJob::D3(*cam)], u64::MAX - i as u64);
            self.queue.submit([enc.finish()]);
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let capture = shot.then(|| self.read_target(0)).flatten();
        (times, capture)
    }

    /// These views recorded and thrown away: what a frame costs the
    /// processor, with nothing drawn (`frame_count_tests`).
    #[cfg(test)]
    pub(crate) fn record_views(&mut self, views: &[ViewJob]) {
        for job in views {
            self.view_texture(job.slot(), 96, 60);
        }
        self.draw_again();
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.draw_views(&mut enc, views, u64::MAX);
        drop(enc);
        self.queue.submit([]);
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    /// The 3D views are drawn next frame, whatever changed.
    fn draw_again(&mut self) {
        for slot in [0, SECOND_SLOT] {
            if let Some(t) = self.targets[slot].as_mut() {
                t.drawn = None;
            }
        }
    }

    /// View target `slot`'s size in pixels.
    pub(crate) fn view_size(&self, slot: usize) -> [u32; 2] {
        self.targets[slot].as_ref().map_or([0, 0], |t| t.size)
    }

    /// Draw `views` into their targets now (never skipped as unchanged)
    /// and wait for the GPU to finish: milliseconds (the benchmark suite).
    pub(crate) fn bench_views(&mut self, views: &[ViewJob]) -> f64 {
        let t0 = std::time::Instant::now();
        for v in views {
            if let Some(t) = self.targets[v.slot()].as_mut() {
                t.drawn = None;
            }
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.draw_views(&mut enc, views, u64::MAX);
        self.queue.submit([enc.finish()]);
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        t0.elapsed().as_secs_f64() * 1000.0
    }

    /// How many lights the shaders take at once on this card: 512, or 256 or
    /// 128 where it binds no more ([`light_rows`]).
    pub(crate) fn lights_taken(&self) -> usize {
        self.lights_taken as usize * 128
    }

    /// The lights and the shadows in the 3D view just drawn, from the packed
    /// lights and what the shadow pass holds.
    fn count_lit(&mut self, cam: &Camera, size: [u32; 2], hd: bool) {
        let vp = cam.view_proj(size[0] as f32 / size[1] as f32, self.fog.far);
        let seen = fio_app::in_view::Seen::new(&vp, cam.pos, self.fog.far);
        let rows = self.light_rows.as_chunks::<16>().0.iter();
        let lit: Vec<bool> = rows.map(|r| seen.lit_by(r)).collect();
        let is_lit = |k: usize| lit.get(k).copied().unwrap_or(false);
        let models = hd.then(|| self.passes.iter().map(|p| p.sun_casters()).sum());
        let shadows = match self.display {
            // Nothing is lit in it.
            Display::Wireframe => 0,
            _ => self.shadows.shown(is_lit, models),
        };
        let lamps = self
            .lamps
            .iter()
            .zip(&lit)
            .filter(|(lamp, lit)| **lamp && **lit);
        self.figures.lit(lamps.count() as u32, shadows);
    }

    /// The figures of `views` drawn now into their targets, and waited for
    /// (an export, the tests; never a frame).
    pub(crate) fn figures_now(
        &mut self,
        views: &[ViewJob],
        chunks: &fio_app::cull::BrushChunks,
    ) -> Option<crate::frame_figures::Figures> {
        self.figures.drop_reading();
        self.figures.ask(0, chunks);
        self.bench_views(views);
        self.figures.sent(
            &self.device,
            &self.memory,
            views.iter().map(ViewJob::slot),
            Default::default(),
        );
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.figures.read(&self.device)
    }

    /// Read view target `slot` back (RGBA8).
    pub(crate) fn read_target(&self, slot: usize) -> Option<Capture> {
        let t = self.targets[slot].as_ref()?;
        let [w, h] = t.size;
        let bpr = (w * 4 + 255) / 256 * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (bpr * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            t.view.texture().as_image_copy(),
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
        let data = slice.get_mapped_range().ok()?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            rgba.extend_from_slice(&data[y * bpr as usize..y * bpr as usize + w as usize * 4]);
        }
        Some(Capture {
            width: w,
            height: h,
            rgba,
        })
    }

    /// Record the passes of the views whose content changed.
    fn draw_views(&mut self, enc: &mut wgpu::CommandEncoder, views: &[ViewJob], generation: u64) {
        let _stage = fio_prof::tally::within("draw");
        self.views_drawn_last = 0;
        let before = drawn::now();
        let both = views.iter().any(|j| matches!(j, ViewJob::Second(_)));
        if let Some(sun) = &mut self.shadows.sun {
            sun.for_view(false, both);
        }
        if let Some(ViewJob::D3(cam)) = views.iter().find(|j| matches!(j, ViewJob::D3(_))) {
            while let Some(i) = self.probes.next() {
                self.take_probe(enc, i, cam);
            }
            if self.lighting == fio_app::quality::Lighting::Full {
                self.view_exposure(cam.pos.map(f64::from));
                let probe = self.probes.nearest(cam.pos).map(|h| (&h.view, h.probe.pos));
                if let Some(a) = self.advanced.as_mut() {
                    if a.env
                        .set_probe(&self.device, &self.queue, probe, self.probes.version)
                    {
                        a.post.set_env(a.env.reflections().clone());
                        self.targets.iter_mut().flatten().for_each(|t| t.hd = None);
                        self.rebind_lights();
                    }
                }
            }
        }
        self.figures.before_view(drawn::now().since(before));
        if self.shows_hd() {
            self.make_targets(views);
        }
        let first = self.fog;
        for job in views {
            self.fog = match job {
                ViewJob::Second(_) => self.fog_second.unwrap_or(first),
                _ => first,
            };
            let slot = job.slot();
            let Some(size) = self.targets[slot].as_ref().map(|t| t.size) else {
                continue;
            };
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (
                generation,
                self.display,
                size,
                self.lights_seen,
                self.fx_lights_seen,
                self.look_seen,
                self.lighting,
            )
                .hash(&mut h);
            let (u, clear): (Vec<f32>, wgpu::Color) = match job {
                ViewJob::D3(cam) | ViewJob::Second(cam) => {
                    (
                        self.textures.map_seen,
                        self.textures.scrolls_seen,
                        self.gui.version,
                        self.advanced.as_ref().map(|a| a.materials.version),
                    )
                        .hash(&mut h);
                    for p in &self.passes {
                        p.key().hash(&mut h);
                    }
                    {
                        use crate::passes::ScenePass;
                        // The sun's map frames this view (around it in a
                        // wide world) before the key and the rows read it.
                        if let Some(sun) = &mut self.shadows.sun {
                            sun.for_view(slot == SECOND_SLOT, both);
                            sun.update_frame(cam.pos.map(f64::from));
                        }
                        self.shadows.key().hash(&mut h);
                    }
                    // Play's portals: their rows, and the clock a pulsing
                    // shimmer moves with.
                    if self.playing && !self.portal_rows.is_empty() {
                        self.portal_rows_seen.hash(&mut h);
                        let pulse = |r: &fio_app::portal_views::PortalRow| {
                            r.shimmer_pulse && r.shimmer == fio_app::portal_views::SHIMMER_FEATHER
                        };
                        if self.portal_rows.iter().any(pulse) {
                            self.clock.to_bits().hash(&mut h);
                        }
                    }
                    self.mirrors_seen.hash(&mut h);
                    self.probes.version.hash(&mut h);
                    hash_f32(
                        &mut h,
                        self.lens_drops[usize::from(slot == SECOND_SLOT)].as_flattened(),
                    );
                    let (u, clear) = self.view_uniform(cam, size);
                    (
                        self.advanced.as_ref().map(|a| a.env.version),
                        self.hd_exposure.to_bits(),
                        self.hd_sky,
                    )
                        .hash(&mut h);
                    (u, clear)
                }
                ViewJob::D2 { u, pool, .. } => {
                    (pool, self.marks.key(), self.textures.map_seen).hash(&mut h);
                    let s = [size[0] as f32, size[1] as f32];
                    let mut f = vec![
                        u.center[0],
                        u.center[1],
                        u.zoom,
                        u.ysign,
                        s[0],
                        s[1],
                        u.grid,
                        0.0,
                    ];
                    f.extend(u.minor);
                    f.extend(u.major);
                    f.extend(u.origin);
                    f.extend([
                        *pool as f32,
                        u.ppp,
                        self.marks
                            .travel
                            .filter(|_| self.marks.show_links)
                            .unwrap_or(-1.0),
                        0.0,
                    ]);
                    let b = u.background;
                    (
                        f,
                        wgpu::Color {
                            r: b[0] as f64,
                            g: b[1] as f64,
                            b: b[2] as f64,
                            a: 1.0,
                        },
                    )
                }
            };
            hash_f32(&mut h, &u);
            let key = h.finish();
            let t = self.targets[slot].as_mut().expect("target");
            if t.drawn == Some(key) && !self.figures.wants(slot) {
                continue;
            }
            t.drawn = Some(key);
            self.views_drawn_last += 1;
            self.figures.begin_view(slot);
            if let ViewJob::Second(_) = job {
                // The views share buffers: the first is drawn before the
                // second writes them.
                let done =
                    std::mem::replace(enc, self.device.create_command_encoder(&Default::default()));
                self.queue.submit([done.finish()]);
            }
            if let ViewJob::D3(cam) | ViewJob::Second(cam) = job {
                // Play's portal views and the mirrors', each into its own
                // target, before the view that shows them.
                self.shadows.eye = cam.pos.map(f64::from);
                let far = self.fog.far;
                let m = cam.view_proj(size[0] as f32 / size[1] as f32, far);
                let seen = fio_app::in_view::Seen::new(&m, cam.pos, far);
                self.shadows.frame = Some((seen, m));
                self.shadows.through.clear();
                self.draw_portal_views(enc, slot, cam, size, clear);
                self.draw_mirror_views(enc, slot, cam, size, clear);
            }

            self.queue.write_buffer(&self.ubufs[slot], 0, bytes(&u));
            if let ViewJob::D3(cam) | ViewJob::Second(cam) = job {
                if self.tris.len > 0 {
                    let vp = cam.view_proj(size[0] as f32 / size[1] as f32, self.fog.far);
                    let [x, y, z] = cam.pos;
                    self.cull
                        .record(&self.queue, enc, &vp, [x, y, z, self.fog.far]);
                    self.figures.culling(
                        &self.device,
                        enc,
                        &self.cull.args,
                        self.cull.chunks(),
                        slot == 0,
                    );
                }
            }
            self.figures.begin_own();
            let hd = is_3d(slot) && self.shows_hd();
            if let ViewJob::D3(cam) | ViewJob::Second(cam) = job {
                self.draw_3d(enc, slot, cam, clear, hd);
                if slot == 0 && self.figures.asked() {
                    self.count_lit(cam, size, hd);
                }
                let drops = &self.lens_drops[usize::from(slot == SECOND_SLOT)];
                if is_3d(slot) && !drops.is_empty() {
                    let t = self.targets[slot].as_ref().expect("target");
                    let lens = self.lens.get_or_insert_with(|| {
                        crate::lens_gfx::Lens::new(&self.device, t.view.texture().format())
                    });
                    lens.draw(&self.device, &self.queue, enc, &t.view, drops);
                }
                self.figures.end_view();
                continue;
            }
            let ViewJob::D2 { pool, u, .. } = job else {
                continue;
            };
            let t = self.targets[slot].as_ref().expect("target");
            let mut pass = begin_view(
                enc,
                &t.view,
                None,
                Some(clear),
                DepthUse::Write { keep: false },
            );
            pass.set_bind_group(0, &self.binds[slot], &[]);
            if u.grid > 0.0 {
                pass.set_pipeline(&self.grid_pipe);
                pass.draw_list(0..3, 0..1);
            }
            self.marks
                .draw_ground(&mut pass, &self.textures.bind, *pool);
            let f = &self.fills[*pool];
            if f.len > 0 {
                pass.set_pipeline(&self.fill_pipe);
                pass.set_vertex_buffer(0, f.buf.slice(..));
                pass.draw_list(0..f.len, 0..1);
            }
            for s in [&self.segs[*pool], &self.overlay[*pool]] {
                if s.len > 0 {
                    pass.set_pipeline(&self.seg_pipe);
                    pass.set_vertex_buffer(0, s.buf.slice(..));
                    pass.draw_list(0..6, 0..s.len);
                }
            }
            self.marks.draw(
                &self.device,
                &self.queue,
                &mut pass,
                &self.textures.bind,
                *pool,
                u,
                size,
            );
            self.figures.end_view();
        }
        self.fog = first;
    }

    /// Play's portal views for the 3D view at `cam` on a target of `size`
    /// (`draw_portals` at depth 1, `portal_views::plan`): each into its
    /// own target ([`PORTAL_SLOT`]..), every stage of the frame drawn from
    /// the virtual camera with the destination's plane as its near plane;
    /// then the portal pass is handed the pictures for the 3D view to lay
    /// over the apertures. Each view's work is submitted before the next
    /// writes the buffers the views share (the culling's planes, the
    /// passes' per-view uniforms). Nothing outside Play.
    fn draw_portal_views(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        shown_in: usize,
        cam: &Camera,
        size: [u32; 2],
        clear: wgpu::Color,
    ) {
        self.portal.clear();
        let shown = usize::from(shown_in == SECOND_SLOT);
        self.portals_shown[shown].clear();
        // (`FIO_PORTAL_VIEWS=0`, a measurement: no portal is given its view,
        // so that what is left of a frame is what they do not cost.)
        let none = std::env::var("FIO_PORTAL_VIEWS").is_ok_and(|v| v.trim() == "0");
        if !self.playing || self.portal_rows.is_empty() || none {
            return;
        }
        fio_prof::scope!("portal views");
        let aspect = size[0] as f32 / size[1] as f32;
        let vp = cam.view_proj(aspect, self.fog.far).map(f64::from);
        let viewport = [0, 0, size[0] as i32, size[1] as i32];
        let (f, _, up) = cam.basis();
        // Depth-clamped apertures: the near plane does not cut them away.
        let near_clip = !self
            .device
            .features()
            .contains(wgpu::Features::DEPTH_CLIP_CONTROL);
        let views = fio_app::portal_views::plan(
            &self.portal_rows,
            cam.pos.map(f64::from),
            f.map(f64::from),
            up.map(f64::from),
            near_clip,
            |c| {
                let r = fio_app::portal_views::screen_rect(c, &vp, viewport, near_clip, true);
                r[2] > 0 && r[3] > 0
            },
        );
        self.portals_shown[shown].extend(views.iter().map(|v| v.aperture));
        if views.is_empty() {
            return;
        }
        // (The lamps that cast shadows are picked once for them all.)
        // (Nor any for a door of light from so far that nothing but light is
        // seen: what is behind it is not drawn.)
        let through = views.iter().filter(|v| !v.dazzles());
        self.shadows.through.extend(through.map(|v| v.eye));
        let hd = self.shows_hd();
        let f32v = |v: [f64; 3]| v.map(|x| x as f32);
        let inner = self.graphics.inner_size(size);
        for (i, v) in views.iter().enumerate() {
            let slot = PORTAL_SLOT + i;
            self.portal_target(slot, inner);
            if v.dazzles() {
                continue;
            }
            // (Each player's, by the eye they see it from.)
            let (from, to) = match shown_in {
                SECOND_SLOT => (self.portal_second, self.portal_views.len()),
                _ => (0, self.portal_second),
            };
            let list = (from..to).find(|&k| self.portal_views[k] == (v.aperture, v.target));
            self.portal_lists[i] = list.map(|k| self.mirror_nodes.len() + k);
            let vcam = Camera {
                pos: f32v(v.eye),
                view: Some([f32v(v.forward), f32v(v.up)]),
                clip: Some(v.clip.map(|x| x as f32)),
                ..*cam
            };
            self.draw_inner_view(enc, slot, &vcam, inner, clear, hd);
        }
        // (With its occlusion and reflections: the other side is to look the
        // same through the portal as from behind it.)
        let resolves = hd && self.hd_effects().resolves();
        let pictures: Vec<&wgpu::TextureView> = (0..views.len())
            .map(|i| {
                let t = self.targets[PORTAL_SLOT + i]
                    .as_ref()
                    .expect("portal target");
                match (hd, t.hd.as_ref()) {
                    // The view's light before the finish: the 3D view's
                    // finish grades it with the rest of the frame.
                    (true, Some(x)) if resolves => &x.resolved,
                    (true, Some(x)) => &x.hdr,
                    _ => &t.view,
                }
            })
            .collect();
        let e = self.hd_exposure;
        self.portal.prepare(
            &self.device,
            &self.queue,
            &self.portal_rows,
            &views,
            &pictures,
            self.clock,
            size,
            |c| {
                if hd {
                    fio_app::hd::display_to_scene(c.map(f64::from), e).map(|v| v as f32)
                } else {
                    c
                }
            },
        );
    }

    /// The world from `cam` into portal or mirror target `slot`, submitted:
    /// the next view writes the buffers the views share.
    fn draw_inner_view(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        slot: usize,
        cam: &Camera,
        size: [u32; 2],
        clear: wgpu::Color,
        hd: bool,
    ) {
        let (u, _) = self.view_uniform(cam, size);
        self.queue.write_buffer(&self.ubufs[slot], 0, bytes(&u));
        if self.tris.len > 0 {
            let vp = cam.view_proj(size[0] as f32 / size[1] as f32, self.fog.far);
            let [x, y, z] = cam.pos;
            self.cull
                .record(&self.queue, enc, &vp, [x, y, z, self.fog.far]);
            self.figures.culling(
                &self.device,
                enc,
                &self.cull.args,
                self.cull.chunks(),
                false,
            );
        }
        self.draw_3d(enc, slot, cam, clear, hd);
        let done = std::mem::replace(enc, self.device.create_command_encoder(&Default::default()));
        self.queue.submit([done.finish()]);
    }

    /// The mirrors in view and those seen in them (`mirror_views::in_view`):
    /// the world from the eye's place behind each glass, with the glass as
    /// the near plane, into a target of its own ([`MIRROR_SLOT`]..), what is
    /// seen in it first; a target is free again once the view that shows it
    /// is drawn. A portal seen in a mirror, or a mirror in a portal, shows
    /// no picture.
    fn draw_mirror_views(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        shown_in: usize,
        cam: &Camera,
        size: [u32; 2],
        clear: wgpu::Color,
    ) {
        self.mirror.clear();
        if self.mirror_nodes.is_empty() || !self.graphics.on(Knob::Mirrors) {
            return;
        }
        fio_prof::scope!("mirror views");
        let aspect = size[0] as f32 / size[1] as f32;
        let far = self.fog.far;
        let (f, _, up) = cam.basis();
        let v32 = |v: [f64; 3]| v.map(|x| x as f32);
        let at = |[eye, f, up]: [[f64; 3]; 3], clip: Option<[f64; 4]>| Camera {
            pos: v32(eye),
            view: Some([v32(f), v32(up)]),
            clip: clip.map(|c| c.map(|x| x as f32)),
            ..*cam
        };
        let look = [cam.pos, f, up].map(|v| v.map(f64::from));
        let nodes = match shown_in {
            SECOND_SLOT => self.mirror_second..self.mirror_nodes.len(),
            _ => 0..self.mirror_second,
        };
        let mut shown = fio_app::mirror_views::in_view(
            &self.mirrors,
            &self.mirror_nodes,
            nodes,
            look,
            |look, clip| at(look, clip).view_proj(aspect, far).map(f64::from),
        );
        // (Each comes after the one it is seen in: the first ones need no other.)
        shown.truncate(self.graphics.get(Knob::Mirrors) as usize);
        let hd = self.shows_hd();
        let size = self.graphics.inner_size(size);
        // Every view comes after those it is seen in: backwards, before them.
        let mut slot_of = [0; MAX_MIRRORS];
        let mut free: Vec<usize> = (0..MAX_MIRRORS).rev().collect();
        for (i, s) in shown.iter().enumerate().rev() {
            let inner: Vec<usize> = (0..shown.len())
                .filter(|&k| shown[k].within == Some(i))
                .collect();
            self.hang_mirrors(&inner, &shown, &slot_of, hd);
            let slot = free.pop().expect("a target for each");
            slot_of[i] = slot;
            self.mirror_slots[slot] = s.node;
            self.portal_target(MIRROR_SLOT + slot, size);
            // Only the part of it that shows, a pixel over.
            let [w, h] = size.map(f64::from);
            let px = |v: f64, n: f64| ((v * 0.5 + 0.5) * n).clamp(0.0, n);
            let (x0, x1) = (
                px(s.part[0], w).floor() - 1.0,
                px(s.part[2], w).ceil() + 1.0,
            );
            let (y0, y1) = (
                px(-s.part[3], h).floor() - 1.0,
                px(-s.part[1], h).ceil() + 1.0,
            );
            let (x0, y0) = (x0.max(0.0) as u32, y0.max(0.0) as u32);
            let (x1, y1) = ((x1 as u32).min(size[0]), (y1 as u32).min(size[1]));
            self.view_part = Some([x0, y0, x1 - x0, y1 - y0]);
            self.draw_inner_view(
                enc,
                MIRROR_SLOT + slot,
                &at(s.look, Some(s.clip)),
                size,
                clear,
                hd,
            );
            self.view_part = None;
            free.extend(inner.iter().map(|&k| slot_of[k]));
        }
        let outer: Vec<usize> = (0..shown.len())
            .filter(|&k| shown[k].within.is_none())
            .collect();
        self.hang_mirrors(&outer, &shown, &slot_of, hd);
    }

    /// The mirrors the next view shows: `which` of `shown`, with the pictures
    /// drawn for them.
    fn hang_mirrors(
        &mut self,
        which: &[usize],
        shown: &[fio_app::mirror_views::Shown],
        slot_of: &[usize; MAX_MIRRORS],
        hd: bool,
    ) {
        let pictures = which.iter().map(|&k| {
            let t = self.targets[MIRROR_SLOT + slot_of[k]]
                .as_ref()
                .expect("mirror target");
            let picture = match (hd, t.hd.as_ref()) {
                (true, Some(x)) => &x.hdr,
                _ => &t.view,
            };
            (shown[k].node, picture)
        });
        self.mirror.prepare(&self.device, pictures);
    }

    /// Probe `i`'s picture (`_capture_reflection_probe`): the world around
    /// it as Classic draws it in Play, whatever the renderer and display.
    fn take_probe(&mut self, enc: &mut wgpu::CommandEncoder, i: usize, cam: &Camera) {
        fio_prof::scope!("reflection probe");
        let size = [self.probes.face_size(); 2];
        self.portal_target(PROBE_SLOT, size);
        let was = (self.playing, self.display, self.hide_nodraw);
        (self.playing, self.display, self.hide_nodraw) = (true, Display::Textured, true);
        let [r, g, b] = self.shown_fog().color.map(f64::from);
        let pos = self.probes.held[i].probe.pos.map(|v| v as f32);
        for (k, view) in crate::probe_gfx::FACES.into_iter().enumerate() {
            let face = Camera {
                pos,
                view: Some(view),
                clip: None,
                fov_y: 90.0,
                near: 1.0,
                ..*cam
            };
            self.draw_inner_view(
                enc,
                PROBE_SLOT,
                &face,
                size,
                wgpu::Color { r, g, b, a: 1.0 },
                false,
            );
            let t = self.targets[PROBE_SLOT].as_ref().expect("probe target");
            self.probes.face(&self.device, enc, k, t.view.texture());
        }
        self.probes.finish(&self.device, enc, i);
        // The reflection map is drawn from it at once, in work of its own.
        let done = std::mem::replace(enc, self.device.create_command_encoder(&Default::default()));
        self.queue.submit([done.finish()]);
        (self.playing, self.display, self.hide_nodraw) = was;
    }

    /// Portal or mirror view target `slot` at `size`: colour and depth as the 3D
    /// view's (Advanced's targets made by its first frame).
    fn portal_target(&mut self, slot: usize, size: [u32; 2]) {
        if self.targets[slot].as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let [w, h] = size;
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let view = make_tex(&self.device, w, h, SCENE_FORMAT, usage);
        let depth = make_tex(
            &self.device,
            w,
            h,
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        self.targets[slot] = Some(Target {
            size,
            view,
            depth: Some(depth),
            // Never shown by the UI.
            id: egui::TextureId::User(u64::MAX - slot as u64),
            drawn: None,
            hd: None,
            edge: None,
            multi: None,
            colour_copy: None,
            frame_bind: None,
        });
    }

    /// The 3D view's uniform (`U`) for `cam` on a target of `size`, and
    /// its clear colour.
    fn view_uniform(&self, cam: &Camera, size: [u32; 2]) -> (Vec<f32>, wgpu::Color) {
        let aspect = size[0] as f32 / size[1] as f32;
        let fu = self.shown_fog();
        let mut u = cam.eye_proj(aspect, fu.far).to_vec();
        let [r, g, b] = fu.color;
        u.extend([
            cam.pos[0],
            cam.pos[1],
            cam.pos[2],
            if self.hide_nodraw { 1.0 } else { 0.0 },
        ]);
        u.extend(fu.fog);
        // (w: the water's clock.)
        u.extend([r, g, b, self.water_time]);
        u.extend([
            fu.ambient[0],
            fu.ambient[1],
            fu.ambient[2],
            if self.playing { 1.0 } else { 0.0 },
        ]);
        u.extend(self.grid_params);
        // Advanced: the exposure, what an indoor reflection finds,
        // the defaults of a surface without a material map, and
        // the fog colour as scene light.
        let e = self.hd_exposure;
        let fog = fio_app::hd::display_to_scene(fu.color.map(f64::from), e);
        u.extend([
            e as f32,
            (1.0 / e.max(1e-6)) as f32,
            fio_app::hd::indoor_ground(fu.ambient.map(f64::from)) as f32,
            fio_app::hd::ROUGHNESS,
        ]);
        u.extend([
            fog[0] as f32,
            fog[1] as f32,
            fog[2] as f32,
            fio_app::hd::METALNESS,
        ]);
        let (_, right, up) = cam.basis();
        u.extend([right[0], right[1], right[2], fu.far]);
        u.extend([
            up[0],
            up[1],
            up[2],
            if self.display == Display::SolidLit {
                1.0
            } else {
                0.0
            },
        ]);
        // Advanced's environment: the sky's ambient, the sky
        // light volume, the reflections' fallbacks, the sun.
        // (Classic has the clouds of it alone, where the map sets them.)
        let drawn = self
            .look
            .clouds
            .filter(|c| c.set || self.lighting == fio_app::quality::Lighting::Full);
        let clouds = crate::passes::atmosphere::cloud_rows(
            drawn.as_ref(),
            self.hd_preset.cloud_shadows,
            self.sky_time,
        );
        if let (Some(a), Some(map)) = (&self.advanced, &self.shadows.sun) {
            let fx = self.hd_effects();
            let mut env = a.env.uniforms(
                self.hd_sky,
                &self.look,
                fu.fog[3] > 0.5,
                fx.reflections,
                a.env.probe_gain(self.view_base_exposure),
            );
            let (_, own) = env.split_at_mut(7 * 4);
            own[..28].copy_from_slice(&map.rows(self.look.sun, self.look.shadow_strength));
            own[28..].copy_from_slice(&clouds);
            u.extend(env);
        } else {
            u.resize(u.len() + crate::hd_env::U_FLOATS - clouds.len(), 0.0);
            u.extend(clouds);
        }
        // Classic's own: its light in display units.
        if !self.shows_hd() {
            let at = u.len() - crate::hd_env::U_FLOATS + 7 * 4;
            let sun = self.look.sun.filter(|_| self.own_sun(false));
            let (rows, light) = match (&self.shadows.sun, sun) {
                (Some(map), Some(sun)) => (
                    map.rows(Some(sun), self.look.shadow_strength),
                    fio_app::hd::classic_sun(&sun, self.look.classic_sun)
                        .map(|v| v * self.classic_gain()),
                ),
                _ => ([0.0; 28], [0.0; 3]),
            };
            u[at..at + 28].copy_from_slice(&rows);
            u[at + 3] = f32::from(sun.is_some());
            u[at + 4..at + 7].copy_from_slice(&light);
        }
        let clear = if self.display == Display::Wireframe {
            wgpu::Color::BLACK
        } else if self.shows_hd() {
            // The clear colour is a display colour too, held as
            // linear light like the rest of the HDR frame.
            let c = fog.map(|v| v.max(0.0));
            wgpu::Color {
                r: c[0],
                g: c[1],
                b: c[2],
                a: 1.0,
            }
        } else {
            wgpu::Color {
                r: r as f64,
                g: g as f64,
                b: b as f64,
                a: 1.0,
            }
        };
        (u, clear)
    }

    /// The 3D view at `cam` into target `slot` (its uniform written):
    /// the shadow maps, the frame's reads planned (passes.rs `Plan`), the
    /// passes' offscreen work, then Classic's view or Advanced's.
    fn draw_3d(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        slot: usize,
        cam: &Camera,
        clear: wgpu::Color,
        hd: bool,
    ) {
        use crate::passes::{Plan, Read, Reads, Stage};
        if let Some(a) = self.advanced.as_ref().filter(|_| hd) {
            // Advanced's frame targets, made at this size once.
            let t = self.targets[slot].as_mut().expect("target");
            if t.hd.is_none() {
                let depth = t.depth.as_ref().expect("the 3D view has depth");
                t.hd = Some(a.post.target(&self.device, t.size, depth, &self.hd_preset));
            }
        }
        // Classic's edge filter reads the finished frame from a target of
        // its own. (Advanced's is the end of its post passes.)
        if !hd && is_3d(slot) && self.antialias.filters(self.edge_filter_own) {
            let filter = self
                .edge_filter
                .get_or_insert_with(|| crate::hd_post::EdgeFilter::new(&self.device, SCENE_FORMAT));
            let t = self.targets[slot].as_mut().expect("target");
            if t.edge.is_none() {
                t.edge = Some(filter.target(&self.device, &self.queue, t.size));
            }
        }
        // The opaque world at more samples a pixel: a player's own view alone.
        let samples = if is_3d(slot) {
            self.antialias.samples()
        } else {
            1
        };
        if samples > 1 {
            let format = if hd { HDR_FORMAT } else { SCENE_FORMAT };
            let resolver = self.resolvers[usize::from(hd)].get_or_insert_with(|| {
                Resolver::new(&self.device, samples, [format, DEPTH_FORMAT], hd)
            });
            let t = self.targets[slot].as_mut().expect("target");
            if !t.multi.as_ref().is_some_and(|m| m.fits(t.size, hd)) {
                t.multi = Some(resolver.targets(&self.device, t.size));
            }
        }
        let size = self.targets[slot].as_ref().expect("target").size;
        let seen_from = match slot.checked_sub(MIRROR_SLOT) {
            Some(k) => self.mirror_slots.get(k).copied(),
            // Player 2's own list is the last (`Sprites::portal_second`).
            None if slot == SECOND_SLOT => Some(self.mirror_nodes.len() + self.portal_views.len()),
            None => slot
                .checked_sub(PORTAL_SLOT)
                .and_then(|k| self.portal_lists[k]),
        };
        let probe = slot == PROBE_SLOT;
        let vp = cam.view_proj(size[0] as f32 / size[1] as f32, self.fog.far);
        let sides = crate::passes::Sides::of(&vp);
        {
            fio_prof::scope!("shadow maps");
            let _stage = fio_prof::tally::within("shadow maps");
            let view = crate::passes::View {
                display: self.display,
                hd,
                own_sun: self.own_sun(hd),
                cam,
                seen_from,
                probe,
                sides: crate::passes::Sides::of(&vp),
                probes: &self.probes,
                size,
                samples,
                groups: [
                    &self.binds[slot],
                    &self.textures.bind,
                    lights_of(&self.light_bind, &self.advanced, hd),
                ],
                far: self.fog.far,
                device: &self.device,
                queue: &self.queue,
            };
            if let Some(sun) = &mut self.shadows.sun {
                // (One pass has such: the models'.)
                let key = self.passes.iter().map(|p| p.sun_casters_key()).sum();
                let (seen, frame) = (sun.models_seen.replace(key), sun.frame);
                let moved = match (seen, frame) {
                    (Some(seen), Some(f)) => {
                        seen != key
                            && self
                                .passes
                                .iter()
                                .any(|p| p.sun_casters_moved(seen, &f.matrix))
                    }
                    _ => true,
                };
                let of = self.passes.iter().map(|p| p.sun_restless());
                let (restless, stand) = of.fold((false, true), |a, b| (a.0 | b.0, a.1 & b.1));
                self.shadows.sun_others = crate::passes::sun_map::Others {
                    moved,
                    restless,
                    stand,
                };
            }
            self.shadows.draw_maps(enc, &view, &self.passes);
            // The models' meshes over the sun's brushes, when it was drawn:
            // all of them into the one map, or those that stand into the
            // standing map, and those that have moved over a copy of it.
            use crate::passes::sun_map::Again;
            use crate::passes::SunCasters;
            let again = self
                .shadows
                .sun_redrawn
                .filter(|_| self.shadows.sun.is_some());
            if let Some(again) = again {
                let standing = again == (Again::Parts { standing: true });
                if again == Again::Whole || standing {
                    for p in &mut self.passes {
                        p.sun_settle(standing);
                    }
                }
                let before = fio_app::drawn::now();
                let sun = self.shadows.sun.as_ref().expect("a sun");
                let texel = sun.frame.map_or(0.0, |f| f.texel as f32);
                let models = |enc: &mut wgpu::CommandEncoder,
                              view: &wgpu::TextureView,
                              which: SunCasters| {
                    let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                        label: Some("sun shadow models"),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        ..Default::default()
                    });
                    pass.set_pipeline(&sun.mesh_pipe);
                    pass.set_bind_group(0, &sun.bind, &[]);
                    for p in &self.passes {
                        p.draw_sun_casters(&mut pass, texel, which);
                    }
                };
                match again {
                    Again::Whole => models(enc, &sun.view, SunCasters::All),
                    Again::Parts { standing } => {
                        if let Some(view) = sun.standing().filter(|_| standing) {
                            models(enc, view, SunCasters::Standing);
                        }
                        let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                            label: Some("sun shadow"),
                            color_attachments: &[],
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: &sun.view,
                                    depth_ops: Some(wgpu::Operations {
                                        load: wgpu::LoadOp::Clear(1.0),
                                        store: wgpu::StoreOp::Store,
                                    }),
                                    stencil_ops: None,
                                },
                            ),
                            ..Default::default()
                        });
                        let (mesh_pipe, bind) = (sun.mesh_pipe.clone(), sun.bind.clone());
                        self.shadows.sun_compose(&mut pass, &self.textures.bind);
                        pass.set_pipeline(&mesh_pipe);
                        pass.set_bind_group(0, &bind, &[]);
                        for p in &self.passes {
                            p.draw_sun_casters(&mut pass, texel, SunCasters::Moving);
                        }
                    }
                }
                if crate::passes::shadows::tell() {
                    let d = fio_app::drawn::now().since(before);
                    eprintln!(
                        "shadow tell: sun map: {} triangles in {} draws after the brushes",
                        d.tris, d.draws
                    );
                }
            }
        }
        // A new shadow array: the light group is made again.
        let bind_version =
            self.shadows.bind_version + (self.shadows.sun.as_ref().map_or(0, |s| s.bound()) << 32);
        if bind_version != self.shadow_bind_seen {
            self.shadow_bind_seen = bind_version;
            self.rebind_lights();
        }
        // What the frame reads from itself as it is drawn, Advanced's
        // resolve (occlusion, reflections onto the opaque world, before
        // anything blended) among it.
        let frame = hd.then(|| self.hd_frame(slot, cam));
        let mut reads = Reads::default();
        for p in self
            .passes
            .iter()
            .filter(|p| p.shown(self.display) && (!probe || p.in_probes()))
        {
            p.reads(&mut reads, &sides);
        }
        if frame.as_ref().is_some_and(|f| f.fx.resolves()) {
            reads.before(Stage::Decals, Read::HOOK);
        }
        // The portals' shimmer mirrors the frame drawn so far (the 3D view
        // only: a portal view shows no portal).
        let shimmer = is_3d(slot) && self.portal.shimmers();
        if shimmer {
            reads.before(Stage::Decals, Read::COLOUR);
        }
        // What may draw colour at a stage: the passes that draw there; the
        // world's surfaces at Opaque, the tint and the GUI screens after
        // Translucent.
        let passes = &self.passes;
        let plan = Plan::new(&reads, |st| {
            matches!(st, Stage::Opaque | Stage::Translucent)
                || (shimmer && st == Stage::Decals)
                || passes.iter().any(|p| {
                    p.shown(self.display) && (!probe || p.in_probes()) && p.stages().contains(&st)
                })
        });
        if plan.splits() {
            self.frame_reads(slot, hd, &plan);
        }
        if let (Some(f), Some(a)) = (&frame, &mut self.advanced) {
            a.post.begin(&self.queue, f);
            if let Some(m) = &self.targets[slot].as_ref().expect("target").multi {
                m.begin(&self.queue, f.exposure);
            }
        }
        let t = self.targets[slot].as_ref().expect("target");
        // The light group the passes see: with the frame's copy and depth
        // when the view's pass is split, else the plain one.
        let lights = match t.frame_bind.as_ref() {
            Some((_, b)) if plan.splits() => b,
            _ => lights_of(&self.light_bind, &self.advanced, hd),
        };
        let view = crate::passes::View {
            display: self.display,
            hd,
            own_sun: self.own_sun(hd),
            cam,
            seen_from,
            probe,
            sides,
            probes: &self.probes,
            size,
            samples,
            far: self.fog.far,
            groups: [&self.binds[slot], &self.textures.bind, lights],
            device: &self.device,
            queue: &self.queue,
        };
        for p in self
            .passes
            .iter_mut()
            .filter(|p| p.shown(view.display) && (!probe || p.in_probes()))
        {
            fio_prof::scope!(p.name());
            p.prepare(enc, &view);
        }
        let mut work = ViewWork::default();
        match (&frame, t.hd.as_ref(), self.advanced.as_ref()) {
            (Some(frame), Some(x), Some(a)) => {
                let mut into = [
                    &x.hdr,
                    &x.data,
                    t.depth.as_ref().expect("the 3D view has depth"),
                ];
                if let Some(Multi {
                    colour,
                    data: Some(data),
                    depth,
                    ..
                }) = &t.multi
                {
                    into = [colour, data, depth];
                }
                let [colour, data, depth] = into;
                {
                    // The world's surfaces, with their data (`_env_phase` 1).
                    let attach = |v, load| {
                        Some(wgpu::RenderPassColorAttachment {
                            view: v,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load,
                                store: wgpu::StoreOp::Store,
                            },
                        })
                    };
                    let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                        label: Some("hd opaque"),
                        color_attachments: &[
                            attach(colour, wgpu::LoadOp::Clear(clear)),
                            attach(data, wgpu::LoadOp::Clear(clear)),
                        ],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: depth,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        ..Default::default()
                    });
                    pass.set_bind_group(0, &self.binds[slot], &[]);
                    pass.set_bind_group(1, &self.textures.bind, &[]);
                    pass.set_bind_group(2, &a.light_bind, &[]);
                    if let Some([x, y, w, h]) = self.view_part {
                        pass.set_scissor_rect(x, y, w, h);
                    }
                    if self.tris.len > 0 && self.display != Display::Wireframe {
                        // The material maps (hd_material_gpu.rs).
                        pass.set_bind_group(3, &a.materials.bind, &[]);
                        pass.set_pipeline(a.pipeline.at(samples));
                        pass.set_vertex_buffer(0, self.tris.buf.slice(..));
                        // The chunks the culling pass kept, in pool order.
                        pass.draw_culled(&self.cull.args, self.cull.chunks());
                    }
                    // The passes' own opaque surfaces (models), with their
                    // data too, so the resolve reflects them.
                    // (Wireframe: lines, drawn with the passes of the stage.)
                    if self.display != Display::Wireframe {
                        for p in &self.passes {
                            p.draw_surfaces(&mut pass, &view);
                        }
                    }
                }
                let resolved =
                    self.draw_stages(enc, slot, &view, &plan, None, Some((x, frame)), &mut work);
                // A portal view stays light (`x.resolved`, or `x.hdr`): the
                // 3D view's finish grades it with the rest of its frame.
                if slot < PORTAL_SLOT {
                    a.post.finish(enc, x, frame, resolved, &t.view);
                }
            }
            _ => {
                self.draw_stages(enc, slot, &view, &plan, Some(clear), None, &mut work);
                if let (Some(edge), Some(filter)) = (&t.edge, &self.edge_filter) {
                    filter.draw(enc, edge, &t.view);
                }
            }
        }
        if slot < PORTAL_SLOT {
            self.view_work = work;
        }
    }

    /// What Advanced's frame draws, for the look, the preset and the
    /// console's `reflections` switch.
    fn hd_effects(&self) -> fio_app::hd::Effects {
        let mut fx = fio_app::hd::Effects::new(&self.look, &self.hd_preset);
        fx.reflections &= !self.no_reflections;
        fx.fxaa = self.antialias.filters(fx.fxaa);
        if self.display == Display::Wireframe {
            // Lines on black: nothing to occlude, reflect or bloom.
            (
                fx.reflections,
                fx.ambient_occlusion,
                fx.bloom,
                fx.sun_shafts,
            ) = (false, 0.0, 0.0, 0.0);
        }
        fx
    }

    /// Advanced's frame values for the 3D view at `cam` (`_env_begin`).
    fn hd_frame(&self, slot: usize, cam: &Camera) -> crate::hd_post::Frame {
        let env = &self
            .advanced
            .as_ref()
            .expect("full lighting draws only once it is made")
            .env;
        let t = self.targets[slot].as_ref().expect("target");
        let aspect = t.size[0] as f32 / t.size[1] as f32;
        let (near, far) = (cam.near, self.fog.far);
        let tn = (cam.fov_y.to_radians() / 2.0).tan();
        let (f, s, up) = cam.basis();
        let mut fx = self.hd_effects();
        if slot >= MIRROR_SLOT {
            // (A mirror's picture, and a probe's, do without: they are
            // never stepped into, as a portal's is.)
            fx.ambient_occlusion = 0.0;
            fx.reflections = false;
        }
        crate::hd_post::Frame {
            fx,
            exposure: self.hd_exposure,
            look: self.graphics.look(self.look),
            basis: [f, s, up],
            // Camera::view_proj's projection terms.
            proj: [
                1.0 / (tn * aspect),
                1.0 / tn,
                far / (near - far),
                near * far / (near - far),
            ],
            cut: cam.cut_depth(aspect, far),
            size: t.size,
            time: self.clock,
            indoor: env.indoor(),
            fallback: env.fallback(self.hd_sky),
            probe: env.probe_gain(self.view_base_exposure),
        }
    }

    /// Target `slot`'s colour copy (when `plan` makes one; Classic's or
    /// Advanced's format) and its frame group: the light group with the
    /// copy and the target's depth (passes.rs), made again only when one
    /// of them is.
    fn frame_reads(&mut self, slot: usize, hd: bool, plan: &crate::passes::Plan) {
        let format = if hd { HDR_FORMAT } else { SCENE_FORMAT };
        let copies = plan.counts().1 > 0;
        let Some(t) = self.targets[slot].as_mut() else {
            return;
        };
        if copies && t.colour_copy.as_ref().is_none_or(|(f, _)| *f != format) {
            let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
            t.colour_copy = Some((
                format,
                make_tex(&self.device, t.size[0], t.size[1], format, usage),
            ));
        }
        let key = (
            self.light_version,
            hd,
            t.colour_copy.as_ref().map(|(f, _)| *f),
        );
        if t.frame_bind.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let Some(depth) = t.depth.as_ref() else {
            return;
        };
        let colour = t
            .colour_copy
            .as_ref()
            .map_or(&self.frame_stand_in.colour, |(_, c)| c);
        let adv = self.advanced.as_ref().filter(|_| hd);
        let bind = light_bind_group(
            &self.device,
            adv.map_or(&self.light_layout, |a| &a.light_layout),
            &self.light_buf,
            &self.cluster_buf,
            &self.shadows,
            [colour, depth],
            &self.frame_stand_in.samp,
            adv.map(|a| &a.env),
            self.card.sun,
            &self.cookies,
        );
        t.frame_bind = Some((key, bind));
    }

    /// The light group made again (new shadow maps or light grid buffer);
    /// the frame groups follow when next used.
    fn rebind_lights(&mut self) {
        self.light_version += 1;
        let f = &self.frame_stand_in;
        let bind = |layout, env| {
            light_bind_group(
                &self.device,
                layout,
                &self.light_buf,
                &self.cluster_buf,
                &self.shadows,
                [&f.colour, &f.depth],
                &f.samp,
                env,
                self.card.sun,
                &self.cookies,
            )
        };
        self.light_bind = bind(&self.light_layout, None);
        let own = self
            .advanced
            .as_ref()
            .map(|a| bind(&a.light_layout, Some(&a.env)));
        if let (Some(a), Some(b)) = (&mut self.advanced, own) {
            a.light_bind = b;
        }
    }

    /// The 3D view's pass (Python's `render_scene`): every stage in order
    /// into the view's colour target and depth, ended and begun again
    /// where `plan` splits it, the hooks then the colour copy there
    /// (passes.rs). Classic (`hd` none): cleared to `clear`, the world's
    /// surfaces first, into the scene target, the sky-cycle tint after the
    /// translucent passes. Advanced: on its opaque world (drawn by
    /// `draw_3d`) in the HDR target, its resolve the first hook before the
    /// decals, after which the frame goes on in the resolved target.
    /// Returns whether the resolve ran.
    #[allow(clippy::too_many_arguments)]
    fn draw_stages(
        &self,
        enc: &mut wgpu::CommandEncoder,
        slot: usize,
        view: &crate::passes::View<'_>,
        plan: &crate::passes::Plan,
        clear: Option<wgpu::Color>,
        hd: Option<(&crate::hd_post::HdTarget, &crate::hd_post::Frame)>,
        work: &mut ViewWork,
    ) -> bool {
        use crate::passes::{Reads, Stage};
        let t = self.targets[slot].as_ref().expect("target");
        let depth = t.depth.as_ref().expect("the 3D view has depth");
        let classic = t.edge.as_ref().map_or(&t.view, |e| &e.view);
        let mut colour = hd.map_or(classic, |(x, _)| &x.hdr);
        let mut resolved = false;
        // The depth is kept past the first pass when a split follows (then
        // read-only, so kept), or Advanced's shafts read it at the finish.
        let keep = plan.splits() || hd.is_some_and(|(_, f)| f.sun().is_some());
        let mut pass = match &t.multi {
            Some(m) => m.begin_view(enc, colour, clear),
            None => begin_view(enc, colour, Some(depth), clear, DepthUse::Write { keep }),
        };
        let part = self.view_part;
        if let Some([x, y, w, h]) = part {
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.set_bind_group(0, &self.binds[slot], &[]);
        pass.set_bind_group(1, &self.textures.bind, &[]);
        let mut lights = lights_of(&self.light_bind, &self.advanced, hd.is_some());
        pass.set_bind_group(2, lights, &[]);
        let wire = self.display == Display::Wireframe;
        if hd.is_none() && self.tris.len > 0 && !wire {
            pass.set_pipeline(self.pipeline.at(view.samples));
            pass.set_vertex_buffer(0, self.tris.buf.slice(..));
            // The chunks the culling pass kept, in pool order.
            pass.draw_culled(&self.cull.args, self.cull.chunks());
        }
        let passes = &self.passes;
        for st in Stage::ALL {
            if st == Stage::Overlay {
                let covers = |p: &&Box<dyn crate::passes::ScenePass>| {
                    p.shown(self.display) && (!view.probe || p.in_probes()) && p.covers(view)
                };
                if passes.iter().any(|p| covers(&p)) {
                    // Frosted glass into the depth, then on as after a split.
                    let binds = |pass: &mut wgpu::RenderPass<'_>, lights| {
                        if let Some([x, y, w, h]) = part {
                            pass.set_scissor_rect(x, y, w, h);
                        }
                        pass.set_bind_group(0, &self.binds[slot], &[]);
                        pass.set_bind_group(1, &self.textures.bind, &[]);
                        pass.set_bind_group(2, lights, &[]);
                    };
                    drop(pass);
                    let write = DepthUse::Write { keep: true };
                    pass = begin_view(enc, colour, Some(depth), None, write);
                    // (Without the frame's depth: it is being written.)
                    let plain = lights_of(&self.light_bind, &self.advanced, hd.is_some());
                    binds(&mut pass, plain);
                    for p in passes.iter().filter(covers) {
                        p.draw_covers(&mut pass, view);
                    }
                    drop(pass);
                    pass = begin_view(enc, colour, Some(depth), None, DepthUse::Read);
                    binds(&mut pass, lights);
                }
                // Classic's grade of the sky cycle's moment, and the map's
                // brightness where it is below 1, after the scene (`_draw_classic_tint`, Forward only); nothing is
                // drawn without one.
                if let (None, Some(c)) = (hd, self.look.classic_frame(is_3d(slot))) {
                    pass.set_pipeline(&self.tint_pipe);
                    pass.set_blend_constant(wgpu::Color {
                        r: c[0] as f64,
                        g: c[1] as f64,
                        b: c[2] as f64,
                        a: 1.0,
                    });
                    pass.draw_list(0..3, 0..1);
                }
                // The GUI screens over the scene (`_draw_gui_surfaces`).
                self.gui
                    .draw(&mut pass, hd.is_some(), &self.textures.bind, lights);
            }
            let split = plan.at(st);
            // The multisampled stages are over: from here on one sample a
            // pixel, its depth written.
            let resolve = t.multi.as_ref().filter(|_| st == Stage::Decals);
            debug_assert!(t.multi.is_none() || st > Stage::Sky || split.is_none());
            if split.is_some() || resolve.is_some() {
                drop(pass);
                if let (Some(m), Some(r)) = (resolve, &self.resolvers[usize::from(hd.is_some())]) {
                    r.resolve(enc, m, hd.map(|(x, _)| [&x.hdr, &x.data]), depth);
                }
                let split = split.unwrap_or_default();
                if split.hooks {
                    if let (Some((x, frame)), Stage::Decals, Some(a)) = (hd, st, &self.advanced) {
                        fio_prof::scope!("hd resolve");
                        if a.post.resolve(enc, x, &frame.fx) {
                            resolved = true;
                            colour = &x.resolved;
                            work.hooks += 1;
                        }
                    }
                    for p in passes
                        .iter()
                        .filter(|p| p.shown(self.display) && (!view.probe || p.in_probes()))
                    {
                        let mut r = Reads::default();
                        p.reads(&mut r, &view.sides);
                        if r.at(st).hook {
                            fio_prof::scope!(p.name());
                            p.hook(st, enc, view, colour);
                            work.hooks += 1;
                        }
                    }
                }
                if split.copy_colour {
                    let (_, copy) = t.colour_copy.as_ref().expect("made by frame_reads");
                    enc.copy_texture_to_texture(
                        colour.texture().as_image_copy(),
                        copy.texture().as_image_copy(),
                        colour.texture().size(),
                    );
                    work.colour_copies += 1;
                }
                pass = begin_view(enc, colour, Some(depth), None, DepthUse::Read);
                if let Some([x, y, w, h]) = part {
                    pass.set_scissor_rect(x, y, w, h);
                }
                lights = view.groups[2];
                pass.set_bind_group(0, &self.binds[slot], &[]);
                pass.set_bind_group(1, &self.textures.bind, &[]);
                pass.set_bind_group(2, lights, &[]);
            }
            if is_3d(slot) && st == Stage::Decals {
                // The apertures' shimmer over the opaque world (its copy).
                self.portal.draw_shimmer(&mut pass, hd.is_some());
            }
            for p in passes.iter().filter(|p| {
                p.stages().contains(&st) && p.shown(self.display) && (!view.probe || p.in_probes())
            }) {
                p.draw(st, &mut pass, view);
            }
            let line_pipe = match &self.advanced {
                Some(a) if hd.is_some() => a.line_pipe.as_ref(),
                _ => self.line_pipe.as_ref(),
            };
            if let (Stage::Opaque, Display::Overlay, Some(lines)) = (st, self.display, line_pipe) {
                if self.tris.len > 0 {
                    pass.set_pipeline(lines.at(view.samples));
                    pass.set_vertex_buffer(0, self.tris.buf.slice(..));
                    pass.draw_culled(&self.cull.args, self.cull.chunks());
                }
            }
            if is_3d(slot) && st == Stage::Opaque {
                // The portal views over their apertures, the opaque world
                // drawn: depth still written here.
                self.portal
                    .draw_views(&mut pass, hd.is_some(), view.samples);
            }
            if (is_3d(slot) || (MIRROR_SLOT..PROBE_SLOT).contains(&slot)) && st == Stage::Opaque {
                self.mirror.draw(&mut pass, hd.is_some(), view.samples);
            }
        }
        resolved
    }

    /// A picture of the interface's, before any of the next frame's.
    pub fn keep_texture(&mut self, id: egui::TextureId, whole: egui::epaint::ImageDelta) {
        self.egui
            .update_texture(&self.device, &self.queue, id, &whole);
    }

    /// The threads that make pipelines, ended.
    pub fn stop_making(&self) {
        self.later.stop();
        if let Some(a) = &self.advanced {
            a.later.stop();
        }
    }

    fn take_textures(&mut self, textures: &egui::TexturesDelta) {
        for (id, deltas) in &textures.set {
            for delta in deltas.iter() {
                self.egui
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
        }
    }

    fn free_textures(&mut self, mut textures: egui::TexturesDelta) {
        for id in &textures.free {
            self.egui.free_texture(id);
        }
        textures.clear();
    }

    /// Draw one frame: the views whose content changed into their targets,
    /// then the egui output onto the surface. With `capture`, read it back.
    pub fn frame(
        &mut self,
        views: &[ViewJob],
        generation: u64,
        jobs: &[egui::ClippedPrimitive],
        textures: egui::TexturesDelta,
        ppp: f32,
        capture: bool,
        grey: Option<fio_app::grey_start::Grey>,
        mut panels: Vec<PanelFrame>,
    ) -> Option<Capture> {
        self.pending.append(textures);
        self.presented = None;
        let acquire = std::time::Instant::now();
        let frame = match self.surface.as_ref().map(|s| s.get_current_texture()) {
            Some(
                wgpu::CurrentSurfaceTexture::Success(f)
                | wgpu::CurrentSurfaceTexture::Suboptimal(f),
            ) => f,
            _ => {
                self.configure();
                // (Minimised or covered: the panels' windows may not be.)
                if !panels.is_empty() {
                    let textures = std::mem::take(&mut self.pending);
                    self.take_textures(&textures);
                    let mut enc = self.device.create_command_encoder(&Default::default());
                    self.draw_views(&mut enc, views, generation);
                    self.queue.submit([enc.finish()]);
                    self.draw_panels(&panels);
                    self.free_textures(textures);
                    panels
                        .drain(..)
                        .for_each(|p| self.free_textures(p.textures));
                }
                return None;
            }
        };
        let acquired = acquire.elapsed();
        let textures = std::mem::take(&mut self.pending);
        self.take_textures(&textures);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.draw_views(&mut enc, views, generation);
        let after = drawn::now();
        let sd = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        let user = self
            .egui
            .update_buffers(&self.device, &self.queue, &mut enc, jobs, &sd);
        let window = frame.texture.create_view(&Default::default());
        // The start's grey: into a picture first, and that onto the window.
        let view = if grey.is_some() {
            let (d, c) = (&self.device, &self.config);
            self.grey
                .get_or_insert_with(|| fio_app::grey_start::GreyPass::new(d, c.format))
                .target(d, c.format, c.width, c.height)
        } else {
            self.grey = None;
            window.clone()
        };
        {
            let pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(CLASSIC_BG),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            drawn::draw_ui(
                &self.egui,
                &mut pass.forget_lifetime(),
                jobs,
                &sd,
                self.figures.asked(),
            );
        }
        if let (Some(g), Some(p)) = (grey, &self.grey) {
            p.draw(&self.queue, &mut enc, &window, g);
        }
        let mut out = None;
        let (w, h) = (self.config.width, self.config.height);
        let bpr = (w * 4 + 255) / 256 * 256;
        let readback = capture.then(|| {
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
            buf
        });
        self.queue.submit(user.into_iter().chain([enc.finish()]));
        // Only now: freeing destroys the texture, and this frame may have
        // drawn one it lets go of (the pause menu's backdrop, on Exit).
        self.draw_panels(&panels);
        self.figures.sent(
            &self.device,
            &self.memory,
            views.iter().map(ViewJob::slot),
            drawn::now().since(after),
        );
        self.free_textures(textures);
        panels
            .drain(..)
            .for_each(|p| self.free_textures(p.textures));
        if let Some(buf) = readback {
            let slice = buf.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            let data = slice.get_mapped_range().expect("map");
            let bgra = matches!(
                self.config.format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            );
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                let row = &data[y * bpr as usize..y * bpr as usize + w as usize * 4];
                for px in row.chunks_exact(4) {
                    if bgra {
                        rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                    } else {
                        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                    }
                }
            }
            out = Some(Capture {
                width: w,
                height: h,
                rgba,
            });
        }
        let present = std::time::Instant::now();
        self.queue.present(frame);
        let now = std::time::Instant::now();
        self.presented = Some(((acquired + (now - present)).as_secs_f64() * 1000.0, now));
        out
    }
}

#[path = "advanced.rs"]
pub mod advanced;

#[cfg(test)]
#[path = "gui_gfx_test.rs"]
mod gui_gfx_test;
#[cfg(test)]
#[path = "mesh_table_test.rs"]
mod mesh_table_test;

#[cfg(test)]
mod tests {
    use super::{gpu_light_row, Camera};

    /// A card takes the most lights whose buffer it binds whole: 512 on one
    /// of wgpu's defaults, 256 where 512 are too many, and 128 on the least.
    #[test]
    fn a_card_takes_the_lights_it_can_bind() {
        use super::{light_rows_in, LIGHT_ROWS, MAX_LIGHTS};
        let of = |l: wgpu::Limits| light_rows_in(l.max_uniform_buffer_binding_size) * 128;
        assert_eq!(LIGHT_ROWS as usize * 128, MAX_LIGHTS);
        assert_eq!(of(wgpu::Limits::default()), 512);
        assert_eq!(of(wgpu::Limits::downlevel_defaults()), 128);
        assert_eq!(of(wgpu::Limits::downlevel_webgl2_defaults()), 128);
        // Each step, to the byte.
        assert_eq!(light_rows_in(512 * 96), 4);
        assert_eq!(light_rows_in(512 * 96 - 1), 2);
        assert_eq!(light_rows_in(256 * 96), 2);
        assert_eq!(light_rows_in(256 * 96 - 1), 1);
        assert_eq!(light_rows_in(0), 1);
    }

    /// A light volume's GPU row says how its box is turned, and no more of
    /// one that is not: the shaders then find the same place to the bit.
    #[test]
    fn a_volumes_row_turns_its_box() {
        let mut row = [
            0.0, 90.0, 0.0, 1.0, 1.0, 1.0, 1.0, 400.0, 10.0, 20.0, 30.0, 0.0, 300.0, 100.0, 40.0,
            2.0,
        ];
        // `volume_off`, as the shaders have it.
        let off = |o: &[f32; 24], p: [f32; 3]| {
            let d = [0, 1, 2].map(|k| p[k] - o[8 + k]);
            let (c, s) = (o[12], o[13]);
            [d[0] * c - d[2] * s, d[1], d[0] * s + d[2] * c].map(f32::abs)
        };
        let straight = gpu_light_row(&row, 0.0);
        assert_eq!(straight[11..14], [0.0, 1.0, 0.0]);
        let p = [-123.456, 77.7, 0.1];
        assert_eq!(
            off(&straight, p),
            [0, 1, 2].map(|k| (p[k] - row[8 + k]).abs())
        );
        row[11] = (35f32.to_radians() / 2.0).tan();
        let turned = gpu_light_row(&row, 0.0);
        assert_eq!(turned[11], 0.0, "no cookie");
        assert_eq!(turned[16..20], straight[16..20]);
        let (s, c) = 35f32.to_radians().sin_cos();
        // 200 along it and 30 across.
        let p = [
            10.0 + 200.0 * c + 30.0 * s,
            25.0,
            30.0 - 200.0 * s + 30.0 * c,
        ];
        let at = off(&turned, p);
        assert!(
            (0..3).all(|k| (at[k] - [200.0, 5.0, 30.0][k]).abs() < 1e-3),
            "{at:?}"
        );
        // A lamp keeps its cookie and its way.
        (row[15], row[11], row[12]) = (0.0, 2.25, 0.5);
        assert_eq!(gpu_light_row(&row, 0.0)[..16], row);
    }

    /// A cut view's depth gives back the distance it was drawn at, all over
    /// the view (blood, scorches and explosions in a mirror or a portal).
    #[test]
    fn a_cut_views_depth_gives_back_the_distance() {
        let cam = Camera {
            pos: [40.0, 60.0, 500.0],
            yaw: 0.4,
            pitch: -0.2,
            fov_y: 90.0,
            near: 0.1,
            view: None,
            clip: Some([0.8, 0.1, 0.59, -400.0]),
        };
        let (aspect, far) = (1.5, 4096.0);
        let (r, vp) = (cam.cut_depth(aspect, far), cam.view_proj(aspect, far));
        for (x, y) in [(0.0, 0.0), (-0.9, 0.4), (0.7, -0.8), (0.95, 0.95)] {
            let ray = cam.ray([x, y], aspect);
            for t in [150.0, 700.0, 2500.0f32] {
                let p = [0, 1, 2].map(|k| cam.pos[k] + ray[k] * t);
                let row =
                    |k: usize| vp[k] * p[0] + vp[4 + k] * p[1] + vp[8 + k] * p[2] + vp[12 + k];
                let d = row(2) / row(3);
                let back = r[3] / (d - (r[0] * x + r[1] * y + r[2]));
                assert!((back - t).abs() < t * 0.01, "{x} {y} {t}: {back}");
            }
        }
        assert_eq!(
            Camera { clip: None, ..cam }.cut_depth(aspect, far),
            [0.0; 4]
        );
    }

    /// Far from the origin a GUI screen, a hair in front of its face, is
    /// still nearer, wherever the eye is (Office_1970s' hall: they vanished).
    #[test]
    fn depth_keeps_its_order_far_from_the_origin() {
        let depth = |cam: &Camera, z: f32| {
            let vp = cam.eye_proj(1.5, 8000.0);
            let p = [40.0 - cam.pos[0], 300.0 - cam.pos[1], z - cam.pos[2]];
            let row = |k: usize| vp[k] * p[0] + vp[4 + k] * p[1] + vp[8 + k] * p[2] + vp[12 + k];
            row(2) / row(3)
        };
        for step in 0..600 {
            let pos = [0.0, 140.0, 5280.0 + step as f32];
            let cam = Camera {
                pos,
                yaw: std::f32::consts::FRAC_PI_2,
                pitch: -0.08,
                fov_y: 90.0,
                near: 0.1,
                view: None,
                clip: None,
            };
            // `LIFT` and the bias of four steps of the depth's last place.
            let (screen, face) = (
                depth(&cam, 5889.95) - 4.0 * f32::EPSILON / 2.0,
                depth(&cam, 5890.0),
            );
            assert!(screen <= face, "{}: {screen} {face}", pos[2]);
        }
    }
}
