// ---- The terrain pass (passes/terrain.rs) ----
// terrain_indexed.vert / terrain_flat.frag, terrain_mesh.vert, the weld
// passes, terrain_skirt.vert / .frag, grass.vert / .frag
// (engine/shaders.py), and Advanced's `_TERRAIN_MAIN` (hd_high/surface.py).

// One terrain's look: `terrain_style.shader_uniforms`, its gradient, its
// sides, its grass, its holes and its welds. Only ever read a field at a
// time (it is 2.4 KB).
struct TLook {
    range: vec4<f32>,       // height range (lo, hi), tiling, smooth shading
    layers: vec4<f32>,      // sand | grass | rock | snow bounds, blend
    slope: vec4<f32>,       // slope rock, contour, contour width, grid
    cell: vec4<f32>,        // grid size, grid origin x and z, cell variation
    wall: vec4<f32>,        // colour, amount
    speckle: vec4<f32>,
    blotch: vec4<f32>,      // the patches
    misc: vec4<f32>,        // wall stripes, band height, hole inset, weld band
    flags: vec4<u32>,       // colour mode, palette size, textures, gradient stops
    flags2: vec4<u32>,      // light steps, dither levels, fixed light, flat mode
    flags3: vec4<u32>,      // holes, blades match the ground, automatic tips
    skirt: vec4<f32>,       // foot, basement, metamorphic top, bed thickness
    edge: vec4<f32>,        // the rectangle: x0, x1, z0, z1
    soil: vec4<f32>,        // soil scale, lean, blade height
    blocks: vec4<f32>,      // Blocks: a block's side and height, its grid's x and z
    grass: vec4<f32>,
    grass_tip: vec4<f32>,
    palette: array<vec4<f32>, 8>,
    grad_c: array<vec4<f32>, 32>,   // colour, stop height
    grad_d: array<vec4<f32>, 32>,   // colour change to the next, width
    holes: array<vec4<f32>, 16>,
    weld_rect: array<vec4<f32>, 8>, // itself, then the welded neighbours
    weld_hole: array<vec4<f32>, 8>, // each neighbour's hole by this one
    own_hole: array<vec4<f32>, 8>,  // this one's hole by each neighbour
    waves: array<vec4<f32>, 24>,
};
@group(3) @binding(0) var<storage, read> tlooks: array<TLook>;
@group(3) @binding(1) var<storage, read> theights: array<f32>;
struct TFrame {
    tex: vec4<u32>,         // the layers' textures (sand, grass, rock, snow)
    maps: vec4<f32>,        // their normal maps' array layer, -1 without
    misc: vec4<f32>,        // time, textures loaded, texture LOD bias's scale
};
@group(3) @binding(2) var<uniform> tframe: TFrame;
@group(3) @binding(3) var tpaint: texture_2d_array<f32>;
@group(3) @binding(4) var tpaint_samp: sampler;
//#advanced
@group(3) @binding(5) var tnormals: texture_2d_array<f32>;
//#both

const SKY_COLOUR: vec3<f32> = vec3<f32>(0.6, 0.75, 0.9);
const GROUND_COLOUR: vec3<f32> = vec3<f32>(0.3, 0.25, 0.2);
const FIXED_SUN: vec3<f32> = vec3<f32>(1.0, 0.95, 0.85);

// ---- Geometry ----
// A drawn chunk (or one of its weld passes or sides), an instance.
struct Rec {
    @location(8) at: vec4<f32>,     // x, z, grid step, gradient's low
    @location(9) more: vec4<f32>,   // gradient's range
    @location(10) c: vec4<u32>,     // resolution, heights from, own look, look
    @location(11) d: vec4<u32>,     // paint layer + 1, weld pass, side
};
struct TV {
    @builtin(position) @invariant pos: vec4<f32>,
    @location(0) wp: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) pc: vec2<f32>,
    @location(3) sn: vec3<f32>,
    @location(4) @interpolate(flat) n: vec3<f32>,
    @location(5) @interpolate(flat) c: vec3<f32>,
    // own look, look, paint layer + 1, weld pass
    @location(6) @interpolate(flat) id: vec4<u32>,
};
fn height_at(r: vec4<u32>, i: i32, k: i32) -> f32 {
    return theights[r.y + u32((i + 1) * (i32(r.x) + 3) + k + 1)];
}
// A height on a chunk's side whose neighbour is at another detail: both
// draw the side through the points they share, so no crack opens (Rust-only).
// `across`: the side runs along x.
fn side_height(r: Rec, p: vec2<i32>, step: i32, across: bool) -> f32 {
    let at = select(p.y, p.x, across);
    let a = (at / step) * step;
    let b = min(a + step, i32(r.c.x));
    let ha = height_at(r.c, select(p.x, a, across), select(a, p.y, across));
    if (a == at) { return ha; }
    let hb = height_at(r.c, select(p.x, b, across), select(b, p.y, across));
    return mix(ha, hb, f32(at - a) / f32(step));
}
fn grid_point(r: Rec, p: vec2<i32>) -> vec3<f32> {
    let res = i32(r.c.x);
    let steps = vec4<i32>((vec4<u32>(r.d.w) >> vec4<u32>(0u, 8u, 16u, 24u)) & vec4<u32>(255u));
    var h: f32;
    if (p.x == 0 && steps.x > 1) { h = side_height(r, p, steps.x, false); }
    else if (p.x == res && steps.y > 1) { h = side_height(r, p, steps.y, false); }
    else if (p.y == 0 && steps.z > 1) { h = side_height(r, p, steps.z, true); }
    else if (p.y == res && steps.w > 1) { h = side_height(r, p, steps.w, true); }
    else { h = height_at(r.c, p.x, p.y); }
    return vec3<f32>(r.at.x + f32(p.x) * r.at.z, h, r.at.y + f32(p.y) * r.at.z);
}
fn gradient_colour(l: u32, h: f32) -> vec3<f32> {
    let n = i32(tlooks[l].flags.w);
    if (n == 0) { return vec3<f32>(0.5); }
    var c = vec3<f32>(0.0);
    for (var s = 0; s < n - 1; s++) {
        let a = tlooks[l].grad_c[s];
        if (h >= a.w && h <= tlooks[l].grad_c[s + 1].w) {
            let d = tlooks[l].grad_d[s];
            let t = select(0.0, (h - a.w) / d.w, d.w > 0.0);
            c = a.rgb + t * d.rgb;
        }
    }
    let last = tlooks[l].grad_c[n - 1];
    if (h > last.w) { c = last.rgb; }
    return c;
}
@vertex fn ground_vs(@builtin(vertex_index) id: u32, r: Rec) -> TV {
    let res = i32(r.c.x);
    let side = res + 1;
    let second = i32(id) >= side * side;
    let g = i32(id) - select(0, side * side, second);
    let i = g / side;
    let k = g - i * side;
    // The triangle whose flat values this point carries: the first of quad
    // (i, k), or the second of quad (i - 1, k - 1).
    let ix = select(i, i - 1, second);
    let iz = select(k, k - 1, second);
    let pa = grid_point(r, vec2<i32>(select(ix, ix + 1, second), iz));
    let pb = grid_point(r, vec2<i32>(ix + 1, select(iz, iz + 1, second)));
    let pc = grid_point(r, vec2<i32>(ix, iz + 1));
    let p = select(pa, pb, second);
    var o: TV;
    let n = cross(pb - pa, pc - pa);
    let len = sqrt(dot(n, n));
    o.n = select(n / len, n, len == 0.0);
    let l = r.c.w;
    if (tlooks[l].flags2.w != 0u) {
        o.c = vec3<f32>(0.7);
    } else {
        let mean = (pa.y + pb.y + pc.y) / 3.0;
        let norm = clamp((mean - r.at.w) / r.more.x, 0.0, 1.0);
        // Python darkens each triangle by its row in the chunk, a ramp that
        // starts again at every chunk's side; here all by the ramp's middle.
        o.c = max(gradient_colour(l, norm) - 0.021, vec3<f32>(0.0));
    }
    let gx = (height_at(r.c, i + 1, k) - height_at(r.c, i - 1, k)) / (2.0 * r.at.z);
    let gz = (height_at(r.c, i, k + 1) - height_at(r.c, i, k - 1)) / (2.0 * r.at.z);
    o.sn = vec3<f32>(-gx, 1.0, -gz) / sqrt(gx * gx + 1.0 + gz * gz);
    o.uv = p.xz / tlooks[l].range.z;
    o.pc = vec2<f32>(f32(i), f32(k)) / f32(max(res, 1));
    o.wp = p;
    o.id = vec4<u32>(r.c.z, l, r.d.x, r.d.y);
    o.pos = clip_of(p);
    return o;
}
@vertex fn blocks_vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec3<f32>,
                     @location(3) uv: vec2<f32>, @location(4) sn: vec3<f32>, r: Rec) -> TV {
    var o: TV;
    o.wp = p;
    o.n = n;
    o.c = c;
    o.uv = uv;
    o.pc = uv;
    o.sn = sn;
    o.id = vec4<u32>(r.c.z, r.c.w, r.d.x, r.d.y);
    o.pos = clip_of(p);
    return o;
}

// ---- The ground's material ----
fn thash(p: vec2<f32>) -> f32 { return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453123); }
fn tnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let a = thash(i);
    let b = thash(i + vec2<f32>(1.0, 0.0));
    let c = thash(i + vec2<f32>(0.0, 1.0));
    let d = thash(i + vec2<f32>(1.0, 1.0));
    let q = f * f * (3.0 - 2.0 * f);
    return mix(a, b, q.x) + (c - a) * q.y * (1.0 - q.x) + (d - b) * q.x * q.y;
}
fn tfbm(p: vec2<f32>) -> f32 {
    return tnoise(p) * 0.6 + tnoise(p * 2.03 + 17.1) * 0.3 + tnoise(p * 4.1 + 5.3) * 0.1;
}
fn height_fraction(l: u32, y: f32) -> f32 {
    let r = tlooks[l].range;
    return clamp((y - r.x) / max(r.y - r.x, 1e-3), 0.0, 1.0);
}
// Sand, grass, rock and snow weights: they sum to one.
fn layer_weights(l: u32, wp: vec3<f32>, slope: f32) -> vec4<f32> {
    let y = tlooks[l].layers;
    let h = height_fraction(l, wp.y) + (tfbm(wp.xz * 0.01) - 0.5) * y.w * 2.0;
    let b = max(y.w, 1e-3);
    let s = smoothstep(y.xyz - b, y.xyz + b, vec3<f32>(h));
    let w = vec4<f32>(1.0 - s.x, s.x - s.y, s.y - s.z, s.z);
    let steep = smoothstep(0.25, 0.5, slope) * tlooks[l].slope.x;
    return mix(w, vec4<f32>(0.0, 0.0, 1.0, 0.0), steep);
}
fn palette_at(l: u32, t: f32) -> vec3<f32> {
    let n = max(i32(tlooks[l].flags.y), 1);
    let x = clamp(t, 0.0, 1.0) * f32(n - 1);
    let i = i32(floor(x));
    return mix(tlooks[l].palette[i].rgb, tlooks[l].palette[min(i + 1, n - 1)].rgb, fract(x));
}
fn band_index(l: u32, y: f32) -> f32 { return floor(y / max(tlooks[l].misc.y, 1e-3) + 0.12); }

struct Ground {
    colour: vec3<f32>,
    norm: vec3<f32>,        // shading normal
    face: vec3<f32>,
    weights: vec4<f32>,     // the textured layers', or 0
};
fn wants_textures(l: u32) -> bool {
    return tlooks[l].flags.x == 0u && tlooks[l].flags.z != 0u && tframe.misc.y > 0.5 && u.up.w < 0.5;
}
// terrain.frag down to its lighting. `dp1`, `dp2`: `wp`'s derivatives;
// `dx`, `dy`: `uv`'s; `px`, `py`: `pc`'s.
fn ground_material(l: u32, wp: vec3<f32>, uv: vec2<f32>, pc: vec2<f32>, sn: vec3<f32>, fnorm: vec3<f32>, vc: vec3<f32>,
                   paint: u32, dp1: vec3<f32>, dp2: vec3<f32>, dx: vec2<f32>, dy: vec2<f32>,
                   px: vec2<f32>, py: vec2<f32>) -> Ground {
    var o: Ground;
    let smooth_norm = normalize(sn);
    var face = normalize(fnorm);
    // The ground is seen from above.
    if (dot(face, smooth_norm) < 0.0) { face = -face; }
    o.face = face;
    o.norm = select(face, smooth_norm, tlooks[l].range.w > 0.5);
    let face_slope = 1.0 - clamp(face.y, 0.0, 1.0);
    let flatness = 1.0 - smoothstep(0.15, 0.35, face_slope);
    let fw_wp = abs(dp1) + abs(dp2);
    let band = tlooks[l].misc.y;
    let mode = tlooks[l].flags.x;
    var c: vec3<f32>;
    if (mode == 1u) {
        c = palette_at(l, height_fraction(l, band_index(l, wp.y) * band));
    } else if (mode == 2u) {
        // Strata: each band one flat colour, its neighbours a little apart.
        let b = band_index(l, wp.y);
        c = palette_at(l, height_fraction(l, b * band));
        let alternate = select(0.93, 1.0, b - 2.0 * floor(b / 2.0) < 0.5);
        c *= alternate * (0.97 + 0.06 * thash(vec2<f32>(b, 3.7)));
    } else if (wants_textures(l)) {
        let w = layer_weights(l, wp, 1.0 - max(smooth_norm.y, 0.0));
        o.weights = w;
        // v runs down the pictures here (textures.rs).
        let t = vec2<f32>(uv.x, -uv.y);
        let tx = vec2<f32>(dx.x, -dx.y) * tframe.misc.z;
        let ty = vec2<f32>(dy.x, -dy.y) * tframe.misc.z;
        c = vec3<f32>(0.0);
        if (w.x > 0.0) { c += w.x * texel(t * 1.5, tframe.tex.x, tx * 1.5, ty * 1.5).rgb; }
        if (w.y > 0.0) { c += w.y * texel(t, tframe.tex.y, tx, ty).rgb; }
        if (w.z > 0.0) { c += w.z * texel(t * 0.5, tframe.tex.z, tx * 0.5, ty * 0.5).rgb; }
        if (w.w > 0.0) { c += w.w * texel(t * 0.8, tframe.tex.w, tx * 0.8, ty * 0.8).rgb; }
        c *= 1.1;
    } else {
        c = vc * 1.1;
    }
    if (paint > 0u) {
        // PAINT_LOD_BIAS -1: half the gradients.
        let p = textureSampleGrad(tpaint, tpaint_samp, clamp(pc.yx, vec2<f32>(0.0), vec2<f32>(1.0)), i32(paint) - 1,
                                  px.yx * 0.5, py.yx * 0.5);
        c = mix(c, p.rgb * 1.1, p.a);
    }
    let cell = tlooks[l].cell;
    let grid_size = max(cell.x, 1e-3);
    let at = (wp.xz - cell.yz) / grid_size;
    if (cell.w > 0.0) {
        c *= 1.0 + (thash(floor(at) + vec2<f32>(0.37, 0.71)) - 0.5) * cell.w * 0.5;
    }
    let blotch = tlooks[l].blotch;
    if (blotch.w > 0.0) {
        let n = tfbm(wp.xz * 0.006);
        let m = smoothstep(0.50, 0.58, n) * blotch.w * flatness;
        let grain = mix(0.88, 1.06, tnoise(wp.xz * 0.45));
        c = mix(c, blotch.rgb * grain * mix(0.8, 1.0, smoothstep(0.5, 0.62, n)), m);
    }
    let wall = tlooks[l].wall;
    if (wall.w > 0.0) {
        let mask = smoothstep(0.35, 0.7, face_slope) * wall.w;
        let yb = wp.y / max(band, 1e-3);
        var w = wall.rgb * mix(0.78, 1.06, fract(yb));
        w *= 1.0 - step(fract(yb * 2.0), 0.18) * tlooks[l].misc.x * 0.35;
        c = mix(c, w, mask);
    }
    let speckle = tlooks[l].speckle;
    if (speckle.w > 0.0) {
        let sc = wp.xz / 3.0;
        let ci = floor(sc);
        let density = speckle.w * smoothstep(0.3, 0.7, tnoise(wp.xz * 0.02)) * flatness;
        let centre = vec2<f32>(thash(ci + 7.3), thash(ci + 19.1)) * 0.6 + 0.2;
        let dot_mask = step(thash(ci), density) * (1.0 - smoothstep(0.16, 0.26, length(fract(sc) - centre)));
        // Far away the dots are smaller than a pixel: their average.
        let far = smoothstep(0.15, 0.5, length(fw_wp.xz / 3.0));
        c = mix(c, speckle.rgb * mix(0.8, 1.1, thash(ci + 3.1)), mix(dot_mask, density * 0.15, far));
    }
    let slope = tlooks[l].slope;
    if (slope.w > 0.0) {
        let fw = max(fw_wp.xz / grid_size, vec2<f32>(1e-4));
        let d = abs(fract(at - 0.5) - 0.5) / fw;
        var line = 1.0 - smoothstep(0.5, 1.5, min(d.x, d.y));
        line *= 1.0 - smoothstep(0.15, 0.4, max(fw.x, fw.y));
        c *= 1.0 - line * slope.w * (1.0 - smoothstep(0.3, 0.6, face_slope));
    }
    if (slope.y > 0.0) {
        let coord = wp.y / max(band, 1e-3) + 0.12;
        let fw = max(fw_wp.y / max(band, 1e-3), 1e-4);
        let f = fract(coord);
        var line = 1.0 - smoothstep(slope.z * 0.5 - 0.5, slope.z * 0.5 + 0.5, min(f, 1.0 - f) / fw);
        line *= 1.0 - smoothstep(0.3, 0.6, fw);
        c *= 1.0 - line * slope.y;
    }
    o.colour = c;
    return o;
}

// ---- Classic light ----
fn bayer2(a0: vec2<f32>) -> f32 {
    let a = floor(a0);
    return fract(dot(a, vec2<f32>(0.5, a.y * 0.75)));
}
// `at`: the pixel, y up (as Python counts it, in a height of fours).
fn bayer4(at: vec2<f32>) -> f32 { return bayer2(at * 0.5) * 0.25 + bayer2(at); }
fn stepped(steps: f32, v: f32) -> f32 {
    if (steps <= 0.0) { return v; }
    return floor(v * steps + 0.5) / steps;
}
// The map's lamps and light volumes on a surface of colour 1
// (terrain.frag's loop; the volumes as `fs`). `fixed_light`: they fall off
// more softly; else their level goes in `steps` (0: smoothly). `shadows`: 0 none (grass), 1 Classic's, 2 Advanced's.
fn terrain_lamps(steps: f32, cell_in: Cell, wp: vec3<f32>, n: vec3<f32>, cookie_px: f32, fixed_light: bool, shadows: i32) -> vec3<f32> {
    var cell = cell_in;
    var r = vec3<f32>(0.0);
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
        var to = light_from(k, wp);
        var colour = b.rgb * cookie_tint(k, wp, cookie_px) * source_fade(k, to);
        if (shape.w > 0.0) {
            let off = volume_off(k, wp);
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
            let diff = max(dot(n, to / max(d, 1e-6)), 0.0);
            var att = select(1.0 - d / b.w, 1.0 - smoothstep(0.0, b.w, d), fixed_light);
            att = att * att;
            var lit = 1.0;
            let si = shadow_slot(k);
            if (shadows > 0 && si >= 0 && diff > 0.0) {
                if (shadows == 2) {
                    lit = cookie_lit(k, 1.0 - point_shadow_hd(si, a.xyz - wp, b.w, diff));
                } else {
                    lit = cookie_lit(k, 1.0 - point_shadow(si, a.xyz - wp, b.w, diff));
                }
            }
            var level = diff * att;
            if (!fixed_light) { level = stepped(steps, level); }
            r += lit * level * colour * a.w;
        }
      }
    }
    return r;
}
fn warmer(c: vec3<f32>) -> vec3<f32> { return mix(vec3<f32>(dot(c, vec3<f32>(0.299, 0.587, 0.114))), c, 1.15); }
// terrain.frag's lighting: as brushes are lit, or by the terrain's own sky
// and sun (Fixed Lighting); fog; the dither.
fn terrain_classic(l: u32, base: vec3<f32>, wp: vec3<f32>, n: vec3<f32>, cell: Cell, cookie_px: f32, at: vec2<f32>, shadows: i32) -> vec3<f32> {
    let fixed_light = tlooks[l].flags2.z != 0u;
    let steps = f32(tlooks[l].flags2.x);
    var r: vec3<f32>;
    if (fixed_light) {
        r = mix(GROUND_COLOUR, SKY_COLOUR, (n.y + 1.0) * 0.5) * 0.3 + u.ambient.xyz;
        let sun = max(dot(n, normalize(vec3<f32>(0.4, 0.7, 0.3))), 0.0);
        r += stepped(steps, (sun + 0.3) / 1.3) * FIXED_SUN * 0.7;
        r += max(dot(n, normalize(vec3<f32>(-0.3, 0.2, -0.4))), 0.0) * 0.2 * SKY_COLOUR;
    } else {
        r = vec3<f32>(0.1) + u.ambient.xyz;
        r += u.sun_col.rgb * stepped(steps, classic_sun_level(wp, n));
    }
    r += terrain_lamps(steps, cell, wp, n, cookie_px, fixed_light, shadows);
    r *= base;
    if (fixed_light) { r = warmer(r); }
    r = mix(r, u.fog_col.rgb, fog_amount(wp));
    let levels = f32(tlooks[l].flags2.y);
    if (levels > 0.0) {
        r = floor(clamp(r, vec3<f32>(0.0), vec3<f32>(1.0)) * levels + bayer4(at)) / levels;
    }
    return r;
}

// ---- Holes and welds (terrain_weld_source) ----
fn in_hole(l: u32, p: vec2<f32>) -> bool {
    let inset = tlooks[l].misc.z;
    for (var i = 0u; i < tlooks[l].flags3.x; i++) {
        let h = tlooks[l].holes[i];
        if (p.x > h.x + inset && p.x < h.y - inset && p.y > h.z + inset && p.y < h.w - inset) { return true; }
    }
    return false;
}
fn weld_inside(r: vec4<f32>, p: vec2<f32>) -> f32 {
    let dx = max(max(r.x - p.x, p.x - r.y), 0.0);
    let dz = max(max(r.z - p.y, p.y - r.w), 0.0);
    if (dx > 0.0 || dz > 0.0) { return -sqrt(dx * dx + dz * dz); }
    return min(min(p.x - r.x, r.y - p.x), min(p.y - r.z, r.w - p.y));
}
fn weld_weight(l: u32, j: u32, hole: vec4<f32>, p: vec2<f32>) -> f32 {
    var d = weld_inside(tlooks[l].weld_rect[j], p);
    if (hole.x < hole.y) { d = min(d, -weld_inside(hole, p)); }
    for (var k = 0u; k < 3u; k++) {
        let w = tlooks[l].waves[j * 3u + k];
        d += w.w * sin(w.x * p.x + w.y * p.y + w.z);
    }
    let t = clamp(0.5 + d / (2.0 * max(tlooks[l].misc.w, 1e-3)), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
// The share of weld pass `n` over the passes before it.
fn weld_share(l: u32, n: u32, p: vec2<f32>) -> f32 {
    let w = weld_weight(l, n, tlooks[l].weld_hole[n], p);
    var total = w + weld_weight(l, 0u, tlooks[l].own_hole[n], p);
    for (var j = 1u; j < n; j++) { total += weld_weight(l, j, tlooks[l].weld_hole[j], p); }
    return select(0.0, w / total, total > 0.0);
}

fn ground_classic(i: TV, shadows: i32) -> vec4<f32> {
    let dp1 = dpdx(i.wp);
    let dp2 = dpdy(i.wp);
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    let px = dpdx(i.pc);
    let py = dpdy(i.pc);
    var cell = cell_bits(i.wp);
    for (var k = 0u; k < LIGHT_ROWS; k++) { cell[k] = CELLS_OF(cell[k]); }
    if (in_hole(i.id.x, i.wp.xz) || beyond(i.wp)) { discard; }
    var a = 1.0;
    if (i.id.w > 0u) {
        a = weld_share(i.id.x, i.id.w, i.wp.xz);
        if (a <= 0.0) { discard; }
    }
    let g = ground_material(i.id.y, i.wp, i.uv, i.pc, i.sn, i.n, i.c, i.id.z, dp1, dp2, dx, dy, px, py);
    return vec4<f32>(terrain_classic(i.id.y, g.colour, i.wp, g.norm, cell, light_pixel_of(i.wp, dp1, dp2, false), vec2<f32>(i.pos.x, -i.pos.y), shadows), a);
}
@fragment fn ground_fs(i: TV) -> @location(0) vec4<f32> { return ground_classic(i, 1); }

// The Wireframe display: its lines coloured by their distance.
fn ground_wire(i: TV) -> vec3<f32> {
    if (in_hole(i.id.x, i.wp.xz) || beyond(i.wp)) { discard; }
    return wire_colour(i.wp);
}
@fragment fn ground_wire_fs(i: TV) -> @location(0) vec4<f32> { return vec4<f32>(ground_wire(i), 1.0); }
@fragment fn ground_wire_fs_hd(i: TV) -> @location(0) vec4<f32> { return vec4<f32>(display_to_scene(ground_wire(i)), 1.0); }
fn skirt_wire(i: SV) -> vec3<f32> {
    if (beyond(i.wall)) { discard; }
    return wire_colour(i.wall);
}
@fragment fn skirt_wire_fs(i: SV) -> @location(0) vec4<f32> { return vec4<f32>(skirt_wire(i), 1.0); }
@fragment fn skirt_wire_fs_hd(i: SV) -> @location(0) vec4<f32> { return vec4<f32>(display_to_scene(skirt_wire(i)), 1.0); }

//#advanced
// A normal map's normal, or the flat one.
fn layer_normal(slot: f32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    if (slot < 0.0) { return vec3<f32>(0.0, 0.0, 1.0); }
    return textureSampleGrad(tnormals, samp, uv, i32(slot + 0.5), dx, dy).xyz * 2.0 - 1.0;
}
@fragment fn ground_fs_hd(i: TV) -> HdOut {
    let dp1 = dpdx(i.wp);
    let dp2 = dpdy(i.wp);
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    let px = dpdx(i.pc);
    let py = dpdy(i.pc);
    var cell = cell_bits(i.wp);
    for (var k = 0u; k < LIGHT_ROWS; k++) { cell[k] = CELLS_OF(cell[k]); }
    let cookie_px = light_pixel_of(i.wp, dp1, dp2, true);
    let l = i.id.y;
    let g = ground_material(l, i.wp, i.uv, i.pc, i.sn, i.n, i.c, i.id.z, dp1, dp2, dx, dy, px, py);
    // _TERRAIN_MAIN: the layers' normal maps on the ground's own axes.
    var n = g.norm;
    var rough = 0.9;
    if (wants_textures(l)) {
        let w = g.weights;
        rough = dot(w, vec4<f32>(0.92, 0.9, 0.82, 0.6));
        let t = vec2<f32>(i.uv.x, -i.uv.y);
        let tx = vec2<f32>(dx.x, -dx.y) * tframe.misc.z;
        let ty = vec2<f32>(dy.x, -dy.y) * tframe.misc.z;
        var tn = vec3<f32>(0.0);
        if (w.x > 0.0) { tn += w.x * layer_normal(tframe.maps.x, t * 1.5, tx * 1.5, ty * 1.5); }
        if (w.y > 0.0) { tn += w.y * layer_normal(tframe.maps.y, t, tx, ty); }
        if (w.z > 0.0) { tn += w.z * layer_normal(tframe.maps.z, t * 0.5, tx * 0.5, ty * 0.5); }
        if (w.w > 0.0) { tn += w.w * layer_normal(tframe.maps.w, t * 0.8, tx * 0.8, ty * 0.8); }
        let det = dx.x * dy.y - dx.y * dy.x;
        if (abs(det) > 1e-16) {
            let pu = (dp1 * dy.y - dp2 * dx.y) / det;
            let pv = (dp2 * dx.x - dp1 * dy.x) / det;
            let lu = dot(pu, pu);
            let lv = dot(pv, pv);
            if (lu > 1e-10 && lv > 1e-10) {
                n = normalize(pu * (tn.x * inverseSqrt(lu)) + pv * (tn.y * inverseSqrt(lv)) + g.norm * max(tn.z, 0.05));
            }
        }
    }
    let nx = dpdx(n);
    let ny = dpdy(n);
    if (in_hole(i.id.x, i.wp.xz) || beyond(i.wp)) { discard; }
    var a = 1.0;
    if (i.id.w > 0u) {
        a = weld_share(i.id.x, i.id.w, i.wp.xz);
        if (a <= 0.0) { discard; }
    }
    let shines = u.sun_col.r + u.sun_col.g + u.sun_col.b > 0.0;
    let sky = shines || u.sky_up.r + u.sky_up.g + u.sky_up.b > 0.0;
    if (!sky || tlooks[l].flags2.x > 0u || tlooks[l].flags2.y > 0u) {
        let c = terrain_classic(l, g.colour, i.wp, g.norm, cell, cookie_px, vec2<f32>(i.pos.x, -i.pos.y), 2);
        return HdOut(vec4<f32>(display_to_scene(c), a), vec4<f32>(0.5, 0.5, 1.0, 1.0));
    }
    // The classic terrain lifts its colours' saturation a little; so here.
    let grey = dot(g.colour, vec3<f32>(0.299, 0.587, 0.114));
    let albedo = to_lin(clamp(mix(vec3<f32>(grey), g.colour, 1.25), vec3<f32>(0.0), vec3<f32>(1.0)));
    // fioShade.
    let to_eye = u.cam.xyz - i.wp;
    let eye_dist = length(to_eye);
    let v = to_eye / max(eye_dist, 1e-4);
    let spread = min(2.0 * 0.25 * (dot(nx, nx) + dot(ny, ny)), 0.36);
    rough = sqrt(clamp(rough * rough + spread, 0.0, 1.0));
    let f0 = vec3<f32>(0.04);
    let open = sky_visible(i.wp, g.face);
    var r = albedo * (sky_light(n, open) + to_lin(vec3<f32>(0.1) + u.ambient.xyz));
    let sf = surf(n, v, albedo, f0, rough);
    if (shines) {
        r += sun_light(sf, i.wp, g.face, 1.0);
    } else {
        // A sky without a sun of its own: the one that has always lit
        // terrain, which casts no shadows.
        let dir = normalize(vec3<f32>(0.4, 0.7, 0.3));
        r += fio_light(sf, dir, vec3<f32>(3.6, 3.15, 2.45)) * smoothstep(0.0, 0.08, dot(g.face, dir));
    }
    for (var word = 0u; word < LIGHT_WORDS; word++) {
      var bits = cell[word >> 2u][word & 3u];
      while (bits != 0u) {
        let k = i32(word * 32u + firstTrailingBit(bits));
        bits = bits & (bits - 1u);
        if (is_stand_in(k)) { continue; }
        let la = lights.l[6 * k];
        let shape = lights.l[6 * k + 3];
        let fit = lights.l[6 * k + 4];
        let lin = lights.l[6 * k + 5];
        let to = light_from(k, i.wp);
        var radiance: vec3<f32>;
        var dir: vec3<f32>;
        if (shape.w > 0.0) {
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
            dir = select(vec3<f32>(0.0, 1.0, 0.0), to / sd, sd > 0.0);
            radiance = lin.rgb * fade * pow(source_fade(k, to), 2.2);
        } else {
            let d2 = dot(to, to);
            if (d2 >= fit.w) { continue; }
            let dist = sqrt(d2);
            dir = to / dist;
            var att = 1.0 - dist / lights.l[6 * k + 1].w;
            att = att * att;
            radiance = lin.rgb * pow(max(la.w * att * source_fade(k, to), 0.0), 2.2) * to_lin(cookie_tint(k, i.wp, cookie_px));
        }
        if (dot(n, dir) <= 0.0) { continue; }
        if (shadow.edges.z < 0.5 && all(radiance == vec3<f32>(0.0))) { continue; }
        var lit = 1.0;
        let si = shadow_slot(k);
        if (si >= 0) {
            lit = cookie_lit(k, 1.0 - point_shadow_hd(si, to, lights.l[6 * k + 1].w, max(dot(g.face, dir), 0.0)));
        }
        r += lit * fio_light(sf, dir, radiance);
      }
    }
    let nov = max(dot(n, v), 1e-3);
    let traced = u.refl_fallback.w < 0.5 && rough < 0.5;
    if (!traced) { r += env_seen(v, n, rough, open) * env_brdf(f0, rough, nov); }
    r = haze(r, i.wp, v, eye_dist, open);
    r = mix(r, u.hd_fog.rgb, fog_amount(i.wp));
    // Alpha below 1 asks the reflection pass for this pixel; a weld pass
    // blends by it instead and leaves the target's own.
    if (i.id.w == 0u && traced) { a = 0.04; }
    return HdOut(vec4<f32>(max(r, vec3<f32>(0.0)), a), vec4<f32>(pack_normal(n), open, rough));
}

//#both
// ---- The terrain's edge: a cliff wall of rock strata ----
struct SV {
    @builtin(position) pos: vec4<f32>,
    @location(0) wp: vec3<f32>,       // the ground read for the top layer
    @location(1) uv: vec2<f32>,
    @location(2) pc: vec2<f32>,
    @location(3) c: vec3<f32>,
    @location(4) wall: vec3<f32>,
    @location(5) top: f32,
    @location(6) @interpolate(flat) n: vec3<f32>,
    @location(7) @interpolate(flat) id: vec2<u32>,   // look, paint layer + 1
};
@vertex fn skirt_vs(@builtin(vertex_index) id: u32, r: Rec) -> SV {
    let res = i32(r.c.x);
    let l = r.c.w;
    let side = r.d.z;
    let j = i32(id / 2u);
    // Counter-clockwise from outside whichever side it is.
    let flip = side == 1u || side == 2u;
    let top = ((id & 1u) == 0u) != flip;
    var g = vec2<i32>(j, res);
    var out2 = vec2<f32>(0.0, 1.0);
    if (side == 0u) { g = vec2<i32>(0, j); out2 = vec2<f32>(-1.0, 0.0); }
    else if (side == 1u) { g = vec2<i32>(res, j); out2 = vec2<f32>(1.0, 0.0); }
    else if (side == 2u) { g = vec2<i32>(j, 0); out2 = vec2<f32>(0.0, -1.0); }
    let rim = grid_point(r, g);
    let h = rim.y;
    var p = rim;
    let lean = tlooks[l].soil.y;
    if (!top) {
        let foot = min(tlooks[l].skirt.x, h - 1.0);
        let reach = (h - foot) * lean;
        // At the world's corners the foot is mitred: no gap between faces.
        let eps = r.at.z * 0.01;
        let along = abs(out2.yx);
        let a = dot(p.xz, along);
        let e = tlooks[l].edge;
        let lo = select(e.x, e.z, side < 2u);
        let hi = select(e.y, e.w, side < 2u);
        var mitre = 0.0;
        if (a <= lo + eps) { mitre = -1.0; } else if (a >= hi - eps) { mitre = 1.0; }
        let q = p.xz + (out2 + along * mitre) * reach;
        p = vec3<f32>(q.x, foot, q.y);
    }
    var o: SV;
    o.n = normalize(vec3<f32>(out2.x, lean, out2.y));
    o.top = h;
    o.wall = p;
    if (tlooks[l].flags2.w != 0u) {
        o.c = vec3<f32>(0.7);
    } else {
        o.c = gradient_colour(l, clamp((h - r.at.w) / r.more.x, 0.0, 1.0));
    }
    // Down the face the ground is read as if folded back over the land.
    let inward = -out2 * (h - p.y);
    o.uv = (rim.xz + inward) / tlooks[l].range.z;
    o.pc = (vec2<f32>(g) + inward / r.at.z) / f32(max(res, 1));
    o.wp = vec3<f32>(rim.x + inward.x, h, rim.z + inward.y);
    o.id = vec2<u32>(l, r.d.x);
    o.pos = clip_of(p);
    return o;
}
// The Blocks look's: upright, from the block's top to the foot.
@vertex fn block_skirt_vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec3<f32>,
                          @location(4) top: vec3<f32>, r: Rec) -> SV {
    let l = r.c.w;
    var o: SV;
    o.n = n;
    o.top = top.y;
    o.wall = p;
    o.c = c;
    let g = p.xz - n.xz * (top.y - p.y);
    o.uv = g / tlooks[l].range.z;
    o.pc = (g - r.at.xy) / (r.at.z * f32(max(r.c.x, 1u)));
    o.wp = vec3<f32>(g.x, top.y, g.y);
    o.id = vec2<u32>(l, r.d.x);
    o.pos = clip_of(p);
    return o;
}
fn hash11(p0: f32) -> f32 {
    var p = fract(p0 * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return fract(p);
}
fn hash12(p: vec2<f32>) -> f32 {
    var q = fract(p.xyx * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
fn hash22(p: vec2<f32>) -> vec2<f32> {
    var q = fract(p.xyx * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}
fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let q = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash12(i), hash12(i + vec2<f32>(1.0, 0.0)), q.x),
               mix(hash12(i + vec2<f32>(0.0, 1.0)), hash12(i + vec2<f32>(1.0, 1.0)), q.x), q.y);
}
fn fbm(p0: vec2<f32>) -> f32 {
    var p = p0;
    var a = 0.5;
    var s = 0.0;
    for (var i = 0; i < 4; i++) {
        s += a * vnoise(p);
        p = p * 2.03 + 17.1;
        a *= 0.5;
    }
    return s / 0.9375;
}
// The nearest and second-nearest points of a jittered grid, and the cell.
fn voronoi(p: vec2<f32>) -> vec4<f32> {
    let i = floor(p);
    let f = fract(p);
    var d1 = 8.0;
    var d2 = 8.0;
    var cell = i;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let o = vec2<f32>(f32(x), f32(y));
            let r = o + hash22(i + o) * 0.85 + 0.075 - f;
            let d = dot(r, r);
            if (d < d1) { d2 = d1; d1 = d; cell = i + o; } else if (d < d2) { d2 = d; }
        }
    }
    return vec4<f32>(sqrt(d1), sqrt(d2), cell);
}
fn line_aa(x: f32, w: f32, aa: f32) -> f32 { return 1.0 - smoothstep(w - aa, w + aa, abs(x)); }
var<private> BEDS: array<vec3<f32>, 8> = array<vec3<f32>, 8>(
    vec3<f32>(0.62, 0.29, 0.21),   // red sandstone
    vec3<f32>(0.80, 0.74, 0.60),   // buff limestone
    vec3<f32>(0.37, 0.51, 0.53),   // teal shale
    vec3<f32>(0.29, 0.30, 0.33),   // grey mudstone
    vec3<f32>(0.79, 0.56, 0.49),   // pink siltstone
    vec3<f32>(0.78, 0.60, 0.36),   // ochre sandstone
    vec3<f32>(0.52, 0.59, 0.66),   // blue-grey limestone
    vec3<f32>(0.89, 0.86, 0.77));  // chalk
// A fossil in the bed, or alpha 0: `q` from its centre, `size` its size.
fn fossil(q: vec2<f32>, size: f32, kind: f32, aa: f32) -> vec4<f32> {
    let bone = vec3<f32>(0.92, 0.87, 0.74);
    let dark = vec3<f32>(0.30, 0.25, 0.20);
    let r = length(q);
    if (kind < 0.30) {
        // Ammonite: a coiled shell with its whorls and ribs.
        if (r > size) { return vec4<f32>(0.0); }
        let a = atan2(q.y, q.x) / 6.2831853;
        let coil = fract(log(r / size + 0.04) * 1.9 - a);
        let ribs = fract(a * 26.0 + r / size * 2.0);
        let rim = 1.0 - smoothstep(size - 1.5 * aa - 0.6, size, r);
        var c = bone * (0.82 + 0.18 * smoothstep(0.0, 0.5, coil));
        c = mix(c, dark, (1.0 - smoothstep(0.0, 0.12, coil)) * 0.8);
        c = mix(c, c * 0.8, step(0.75, ribs) * 0.6);
        return vec4<f32>(mix(dark, c, rim), 1.0);
    }
    if (kind < 0.55) {
        // Fish skeleton: spine, ribs and a skull.
        let x = q.x / size;
        let y = q.y / size;
        let spine = line_aa(y, 0.06, aa / size) * step(abs(x + 0.15), 1.05);
        let env = max(0.0, 0.48 * (1.0 - abs(x + 0.1)));
        let ribs = line_aa(fract(x * 4.5) - 0.5, 0.11, aa * 4.5 / size) * step(abs(y), env) * step(-1.0, x) * step(x, 0.75);
        let skull = 1.0 - smoothstep(0.30, 0.30 + aa / size, length(vec2<f32>((x - 1.05) * 0.9, y)));
        let eye = 1.0 - smoothstep(0.07, 0.07 + aa / size, length(vec2<f32>(x - 1.12, y - 0.06)));
        let tail = step(x, -1.05) * step(-1.5, x) * step(abs(y), (-1.05 - x) * 0.9 + 0.04);
        let m = max(max(spine, ribs), max(skull, tail));
        return vec4<f32>(mix(bone, dark, eye * 0.9), max(m, 0.0));
    }
    if (kind < 0.80) {
        // Bivalve: a ribbed fan.
        let s = vec2<f32>(q.x, q.y + size * 0.55);
        let sr = length(s);
        let sa = atan2(s.x, s.y);
        if (sr > size * 1.15 || abs(sa) > 1.0) { return vec4<f32>(0.0); }
        let ribs = 0.5 + 0.5 * cos(sa * 22.0);
        let edge = 1.0 - smoothstep(size * 1.15 - 2.0 * aa, size * 1.15, sr);
        return vec4<f32>(mix(dark, bone * (0.78 + 0.22 * ribs), edge), 1.0);
    }
    // Trilobite: a segmented oval.
    let e = q / vec2<f32>(size * 0.62, size);
    let er = length(e);
    if (er > 1.0) { return vec4<f32>(0.0); }
    let seg = fract(e.y * 5.5);
    let lobe = abs(abs(e.x) - 0.33);
    var c = bone * 0.86;
    c = mix(c, dark, (1.0 - smoothstep(0.0, 0.18, seg)) * 0.55 * step(e.y, 0.45));
    c = mix(c, dark, line_aa(lobe, 0.03, aa / size) * 0.5);
    c = mix(dark, c, 1.0 - smoothstep(1.0 - 2.0 * aa / size, 1.0, er));
    return vec4<f32>(c, 1.0);
}
fn turned(a: f32, q: vec2<f32>) -> vec2<f32> { return vec2<f32>(cos(a) * q.x + sin(a) * q.y, cos(a) * q.y - sin(a) * q.x); }
// The wall's colour, and how much of the light turns to the open ground
// (the top layer is lit as the land is).
// In blocks, `b` is the middle of the block `p` is in and `f_` how far up it
// and from its nearest upright joint, in blocks; else `b` is `p` and `f_.x`
// how far up the bed.
fn strata(l: u32, p: vec3<f32>, b: vec3<f32>, f_: vec2<f32>, top: f32, ground: vec3<f32>, dp1: vec3<f32>, dp2: vec3<f32>, u_fw: f32, sw_fw: f32,
          u_: f32, g: f32, sw: f32) -> vec4<f32> {
    let floor_y = tlooks[l].skirt.x;
    let bed = tlooks[l].skirt.w;
    let soil = tlooks[l].soil.x;
    let blocky = tlooks[l].blocks.x > 0.0;
    let lines = select(1.0, 0.0, blocky);
    let s = p.x + p.z;
    let sb = b.x + b.z;
    let s_fw = abs(dp1.x + dp1.z) + abs(dp2.x + dp2.z);
    let aa = max(max(s_fw, abs(dp1.y) + abs(dp2.y)), 1e-3);
    // Fine detail fades out where a pixel covers more than it can show.
    let detail = 1.0 - smoothstep(1.2, 4.0, aa);
    let depth = top - p.y;
    let layer = top - b.y;
    let sy = vec2<f32>(s, p.y);
    let grain = vnoise(sy * 0.55) - 0.5;
    let grain2 = vnoise(sy * 2.3 + 7.0) - 0.5;
    // Soil horizons, following the surface.
    // The top layer is the ground's own (grass, sand, snow), then it turns
    // into the rock over the next (owner; Python has brown earth there).
    var topsoil = (15.0 + 8.0 * vnoise(vec2<f32>(sb / 45.0, 1.3))) * soil;
    topsoil = max(topsoil, select(0.6 * bed, tlooks[l].blocks.y, blocky));
    let lip = topsoil * (0.3 + 0.15 * vnoise(vec2<f32>(s * 0.35, 3.0)));
    var under = (13.0 + 11.0 * vnoise(vec2<f32>(sb / 140.0, 7.7))) * soil;
    under = max(under, select(bed, 2.0 * tlooks[l].blocks.y, blocky));
    let subsoil = topsoil + under;
    let rv = voronoi(sy / (6.0 * soil));
    let rockhead = subsoil + (vnoise(vec2<f32>(sb / 60.0, 2.2)) - 0.5) * 10.0 * soil;
    let rubble = step(hash12(rv.zw), 0.55) * step(rv.x, 0.42) * smoothstep(rockhead - 10.0 * soil, rockhead, layer);
    // Bedrock: the beds, folded (`g` the height less the folds, `u_` it in
    // beds).
    let id = floor(u_);
    let f = f_.x;
    let uaa = max(u_fw, 1e-4);
    let kind = clamp(i32(hash11(id * 1.37 + 11.0) * 8.0), 0, 7);
    var rock = BEDS[kind] * (0.88 + 0.22 * hash11(id * 7.13 + 2.0));
    if (kind == 0 || kind == 5) {
        // Sandstone: grain and slanted cross-bedding.
        let dir = select(-1.0, 1.0, hash11(id * 3.1) < 0.5);
        let bed_line = fract((g + dir * s * 0.45) / (bed * 0.16));
        rock *= 1.0 - 0.10 * line_aa(bed_line - 0.5, 0.06, uaa * 6.0) * detail;
        rock *= 1.0 + 0.16 * grain * detail;
    } else if (kind == 1 || kind == 6) {
        // Limestone: blocks with mortar-like joints, two courses a bed.
        let rowv = f * 2.0;
        let row = floor(rowv);
        let jx = s / (bed * 1.25) + hash11(id * 5.0 + row * 1.7) * 7.0;
        let vj = 1.0 - smoothstep(0.0, max(s_fw / (bed * 1.25) * 1.5, 0.015), min(fract(jx), 1.0 - fract(jx)));
        let hj = 1.0 - smoothstep(0.0, max(u_fw * 2.0 * 1.5, 0.02), min(fract(rowv), 1.0 - fract(rowv)));
        rock *= 0.92 + 0.14 * hash12(vec2<f32>(floor(jx), id * 2.0 + row));
        rock *= 1.0 - 0.38 * max(vj, hj) * detail;
        rock *= 1.0 + 0.10 * grain2 * detail;
    } else if (kind == 2 || kind == 3) {
        // Shale and mudstone: tight laminations.
        let lam = sin(g * 1.9 + vnoise(vec2<f32>(s * 0.02, g * 0.1)) * 4.0);
        rock *= 1.0 + 0.09 * lam * detail;
        rock *= 1.0 + 0.08 * grain * detail;
    } else if (kind == 4) {
        rock *= 1.0 + 0.07 * sin(g * 0.9 + grain * 2.0) * detail;
        rock *= 1.0 + 0.10 * grain2 * detail;
    } else {
        // Chalk with a line of dark flint nodules.
        let fc = vec2<f32>(s / 9.0, id);
        let fx = fract(fc.x) - 0.5;
        let fy = (f - (0.3 + 0.4 * hash11(id * 9.0))) * bed / 9.0;
        let nodule = step(hash12(floor(fc)), 0.45)
                   * (1.0 - smoothstep(0.18, 0.18 + aa / 9.0, length(vec2<f32>(fx, fy * 1.6))));
        rock = mix(rock * (1.0 + 0.06 * grain), vec3<f32>(0.20, 0.21, 0.24), nodule * detail);
    }
    // A coal seam at the foot of some beds; the parting between beds.
    let coal = step(0.86, hash11(id * 3.33 + 1.0)) * (1.0 - smoothstep(0.10, 0.10 + uaa, f));
    rock = mix(rock, vec3<f32>(0.08, 0.08, 0.09) + 0.05 * grain2, coal);
    let contact_ = 1.0 - smoothstep(0.0, uaa * 1.5, min(f, 1.0 - f) - 0.008);
    rock = mix(rock, rock * 0.5, contact_ * 0.7);
    rock *= 1.0 - 0.07 * smoothstep(0.55, 0.9, fbm(vec2<f32>(s / 26.0, p.y / 48.0) + 2.0));
    // Fossils, in the sedimentary beds only; rare gold nuggets.
    let sg = vec2<f32>(s, g);
    let fossils = max(30.0, bed * 0.85);
    let cell = floor(sg / fossils);
    if (hash12(cell + 0.5) < 0.07 && detail > 0.0) {
        let centre = (cell + 0.25 + 0.5 * hash22(cell)) * fossils;
        let size = fossils * (0.20 + 0.12 * hash12(cell + 3.7));
        let q = turned((hash12(cell + 9.1) - 0.5) * 1.2, sg - centre);
        let fo = fossil(q, size, hash12(cell + 1.9), aa);
        rock = mix(rock, fo.rgb, fo.a * detail);
    }
    let ores = max(22.0, bed * 0.65);
    let ocell = floor(sg / ores);
    if (hash12(ocell + 4.2) < 0.02) {
        let q = turned(hash12(ocell) * 3.14159, sg - (ocell + 0.3 + 0.4 * hash22(ocell + 2.0)) * ores);
        let r = (2.2 + 1.6 * hash12(ocell + 8.0)) * ores / 22.0;
        let d = abs(q.x) * 0.9 + abs(q.y) * 1.35 + 0.35 * abs(q.x + q.y);
        let nug = 1.0 - smoothstep(r - aa, r + aa, d);
        let rim = 1.0 - smoothstep(r * 0.7 - aa, r * 0.7 + aa, d);
        let gold = mix(vec3<f32>(0.55, 0.38, 0.08), vec3<f32>(0.98, 0.78, 0.22) * (0.9 + 0.2 * grain2), rim);
        rock = mix(rock, gold, nug);
    }
    // The folded metamorphic band and the crystalline basement.
    let base_top = tlooks[l].skirt.y + (fbm(vec2<f32>(sb / 500.0, 9.0)) - 0.5) * 90.0;
    let meta_top = tlooks[l].skirt.z + (fbm(vec2<f32>(sb / 650.0, 5.0)) - 0.5) * 110.0;
    if (b.y < meta_top) {
        // Schist: tight, swirling folds in reds and browns.
        var schist = mix(vec3<f32>(0.44, 0.20, 0.16), vec3<f32>(0.62, 0.32, 0.24), 0.5 + 0.5 * sin(sw));
        schist = mix(schist, vec3<f32>(0.30, 0.14, 0.11),
                     line_aa(fract(sw / 6.2831853) - 0.5, 0.035, sw_fw / 6.2831853) * detail * 0.7);
        schist *= 1.0 + 0.10 * grain2 * detail;
        let unconf = 1.0 - smoothstep(0.0, aa * 1.5, abs(p.y - meta_top) - 0.6);
        rock = mix(schist, vec3<f32>(0.12, 0.10, 0.09), unconf * 0.85 * lines);
    }
    if (b.y < base_top) {
        // Granite / basalt: dark angular blocks with lighter fractures.
        let warp = vec2<f32>(fbm(sy / 90.0), fbm(sy / 90.0 + 4.0)) - 0.5;
        let v = voronoi(sy / 26.0 + warp * 1.4);
        var crystal = mix(vec3<f32>(0.17, 0.18, 0.21), vec3<f32>(0.34, 0.35, 0.38), hash12(v.zw));
        crystal *= 0.85 + 0.3 * smoothstep(0.0, 0.6, v.x);
        let crack = 1.0 - smoothstep(0.0, max(aa / 26.0 * 1.5, 0.015), v.y - v.x - 0.03);
        crystal = mix(crystal, vec3<f32>(0.07, 0.07, 0.08), crack * 0.9);
        crystal *= 1.0 + 0.12 * grain2 * detail;
        crystal = mix(crystal, vec3<f32>(0.62, 0.60, 0.58), step(0.93, hash12(floor(sy * 0.8))) * 0.5 * detail);
        let unconf = 1.0 - smoothstep(0.0, aa * 1.5, abs(p.y - base_top) - 0.8);
        rock = mix(crystal, vec3<f32>(0.06, 0.06, 0.07), unconf * 0.9 * lines);
    }
    if (blocky) { rock *= 0.92 + 0.16 * hash12(vec2<f32>(sb, b.y) * 0.37); }
    // Soil over rock.
    var col = rock;
    if (layer < rockhead && rubble < 0.5) {
        let t = clamp((layer - topsoil) / max(subsoil - topsoil, 1e-3), 0.0, 1.0);
        let turf = ground * mix(1.0, 0.9, clamp(depth / max(topsoil, 1e-3), 0.0, 1.0)) * (1.0 + 0.08 * grain2 * detail);
        // Blocks turn a speck at a time.
        let turn = smoothstep(0.0, 1.0, t);
        col = mix(turf, rock, select(turn, step(hash12(sy * 0.731 + 3.1), turn), blocky && detail > 0.0));
        // Stones in it, as they come nearer the rock.
        let pv = voronoi(sy / (3.2 * soil));
        let pebble = step(hash12(pv.zw + 1.3), 0.22 * turn) * (1.0 - smoothstep(0.26, 0.26 + aa / (3.2 * soil), pv.x));
        col = mix(col, rock * (0.8 + 0.4 * hash12(pv.zw)), pebble * detail);
        // Roots hanging down from the surface.
        // Of grass alone: none in sand or snow.
        let grassy = smoothstep(1.0, 1.15, ground.g / max(max(ground.r, ground.b), 1e-3));
        let cw = 9.0 * soil;
        let ci = floor(s / cw);
        for (var k = -1; k <= 1; k++) {
            let c = ci + f32(k);
            if (hash11(c * 1.7 + 0.3) > 0.6) { continue; }
            let len = topsoil * (0.8 + 1.8 * hash11(c + 3.1));
            let along = clamp(depth / len, 0.0, 1.0);
            let rx = (c + 0.2 + 0.6 * hash11(c)) * cw + sin(depth * 0.45 / soil + c) * 1.4 * soil * along
                   + (hash11(c + 5.0) - 0.5) * depth * 0.6;
            let root = line_aa(s - rx, 0.55 * soil * (1.0 - along) + 0.1, aa) * step(depth, len);
            col = mix(col, vec3<f32>(0.13, 0.09, 0.06), root * detail * grassy);
        }
    }
    if (blocky) {
        // Each block's joints.
        let size = tlooks[l].blocks;
        let e = min(f_.y * size.x, min(f, 1.0 - f) * size.y);
        let w = 0.02 * size.x;
        col *= 1.0 - 0.3 * detail * (1.0 - smoothstep(w, w + aa, e));
    }
    // The lip is the ground itself; a dark foot, so the block reads as a cut.
    col = mix(col, ground, 1.0 - smoothstep(lip - aa, lip + aa, depth));
    col *= mix(0.35, 1.0, smoothstep(floor_y, floor_y + 14.0, p.y));
    let seam = 1.0 - smoothstep(topsoil, topsoil + 0.6 * (subsoil - topsoil), depth);
    return vec4<f32>(col, seam);
}
fn skirt_colour(i: SV, shadows: i32) -> vec3<f32> {
    let dg1 = dpdx(i.wp);
    let dg2 = dpdy(i.wp);
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    let px = dpdx(i.pc);
    let py = dpdy(i.pc);
    let dp1 = dpdx(i.wall);
    let dp2 = dpdy(i.wall);
    var cell = cell_bits(i.wall);
    for (var k = 0u; k < LIGHT_ROWS; k++) { cell[k] = CELLS_OF(cell[k]); }
    let l = i.id.x;
    // In blocks the rock is laid by the block, and painted an eighth of one
    // at a time.
    var p = i.wall;
    var b = p;
    let size = tlooks[l].blocks;
    let blocky = size.x > 0.0;
    var in_block = vec2<f32>(0.0);
    if (blocky) {
        let at = p.xz - i.n.xz * size.x * 0.3 - size.zw;
        let small = size.xy / 8.0;
        let down = max(i.top - p.y, 0.0);
        let row = floor(down / size.y);
        let along = dot(abs(i.n.zx), i.wall.xz - size.zw) / size.x;
        in_block = vec2<f32>(1.0 - fract(down / size.y), abs(fract(along + 0.5) - 0.5));
        let bx = (floor(at / size.x) + 0.5) * size.x + size.zw;
        b = vec3<f32>(bx.x, i.top - (row + 0.5) * size.y, bx.y);
        let px_ = (floor(at / small.x) + 0.5) * small.x + size.zw;
        p = vec3<f32>(px_.x, i.top - (floor(down / small.y) + 0.5) * small.y, px_.y);
    }
    let sy = vec2<f32>(p.x + p.z, p.y);
    // What the strata take the pixel's footprint of, while every lane runs.
    let bed = tlooks[l].skirt.w;
    let fold = (fbm(b.xz / 1600.0) - 0.5) * min(bed * 10.0, 520.0)
             + (fbm(b.xz / 420.0 + 5.3) - 0.5) * min(bed * 2.4, 110.0);
    let g = p.y - fold;
    var beds = (b.y - fold) / bed;
    beds += 1.25 * vnoise(vec2<f32>(beds * 0.2, 3.7)) + 0.3 * vnoise(vec2<f32>(beds * 0.9, 8.1));
    let sw = p.y * 0.22 + (fbm(sy / 70.0) - 0.5) * 9.0 + (fbm(sy / 22.0 + 3.0) - 0.5) * 2.5;
    let rise = abs(dp1.y) + abs(dp2.y);
    let beds_fw = select(fwidth(beds), rise / max(size.y, 1e-3), blocky);
    let sw_fw = select(fwidth(sw), rise * 0.22, blocky);
    if (beyond(i.wall)) { discard; }
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let ground = ground_material(l, i.wp, i.uv, i.pc, up, up, i.c, i.id.y, dg1, dg2, dx, dy, px, py).colour;
    let c = strata(l, p, b, select(vec2<f32>(fract(beds), 0.0), in_block, blocky), i.top, ground, dp1, dp2, beds_fw, sw_fw, beds, g, sw);
    let n = normalize(mix(normalize(i.n), up, select(c.w, 0.0, blocky)));
    return terrain_classic(l, c.rgb, i.wall, n, cell, light_pixel_of(i.wall, dp1, dp2, false), vec2<f32>(i.pos.x, -i.pos.y), shadows);
}
@fragment fn skirt_fs(i: SV) -> @location(0) vec4<f32> { return vec4<f32>(skirt_colour(i, 1), 1.0); }
@fragment fn skirt_fs_hd(i: SV) -> HdOut {
    return HdOut(vec4<f32>(display_to_scene(skirt_colour(i, 2)), 1.0), vec4<f32>(0.5, 0.5, 1.0, 1.0));
}

// ---- Grass ----
const GRASS_LOD_START: f32 = 350.0;
const GRASS_LOD_END: f32 = 700.0;
const GRASS_FADE_START: f32 = 2400.0;
const GRASS_FADE_END: f32 = 3072.0;
const GRASS_WIDTH: f32 = 0.35;
const GRASS_WIND: f32 = 0.65;
struct GV {
    @builtin(position) pos: vec4<f32>,
    @location(0) wp: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) h: f32,
    @location(3) tint: vec3<f32>,
    @location(4) ground: vec3<f32>,
    @location(5) @interpolate(flat) look: u32,
};
fn hash1(n: f32) -> f32 { return fract(sin(n) * 43758.5453123); }
fn mod289(x: vec4<f32>) -> vec4<f32> { return x - 289.0 * floor(x / 289.0); }
fn permute(x: vec4<f32>) -> vec4<f32> { return mod289(((x * 34.0) + 1.0) * x); }
// Classic Perlin 2D noise by Stefan Gustavson (MIT).
fn cnoise(p: vec2<f32>) -> f32 {
    let pi = mod289(floor(p.xyxy) + vec4<f32>(0.0, 0.0, 1.0, 1.0));
    let pf = fract(p.xyxy) - vec4<f32>(0.0, 0.0, 1.0, 1.0);
    let fx = pf.xzxz;
    let fy = pf.yyww;
    let i = permute(permute(pi.xzxz) + pi.yyww);
    var gx = 2.0 * fract(i * 0.0243902439) - 1.0;
    let gy = abs(gx) - 0.5;
    gx = gx - floor(gx + 0.5);
    var g00 = vec2<f32>(gx.x, gy.x);
    var g10 = vec2<f32>(gx.y, gy.y);
    var g01 = vec2<f32>(gx.z, gy.z);
    var g11 = vec2<f32>(gx.w, gy.w);
    let norm = 1.79284291400159 - 0.85373472095314 * vec4<f32>(dot(g00, g00), dot(g01, g01), dot(g10, g10), dot(g11, g11));
    g00 *= norm.x; g01 *= norm.y; g10 *= norm.z; g11 *= norm.w;
    let n00 = dot(g00, vec2<f32>(fx.x, fy.x));
    let n10 = dot(g10, vec2<f32>(fx.y, fy.y));
    let n01 = dot(g01, vec2<f32>(fx.z, fy.z));
    let n11 = dot(g11, vec2<f32>(fx.w, fy.w));
    let t = pf.xy;
    let fade = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let nx = mix(vec2<f32>(n00, n01), vec2<f32>(n10, n11), fade.x);
    return 2.3 * mix(nx.x, nx.y, fade.y);
}
// One blade's bend: where its centre line is at height fraction `h`.
struct Bend { forward: vec2<f32>, wind: vec2<f32>, strength: f32, start: f32, strong: f32, gentle: f32, lod: f32 };
fn centre_offset(b: Bend, h: f32) -> vec2<f32> {
    let t = clamp((h - b.start) / (1.0 - b.start), 0.0, 1.0);
    let bend = mix(2.0 * (1.0 - t) * t * 0.1 + t * t, h, b.lod);
    let sway = mix(t, h, b.lod);
    return b.forward * (b.strength * bend + b.gentle * sway) + b.wind * (b.strong * mix(h * h, h, b.lod));
}
// `id`: (look * 2 + (1 far)) * 32 + the blade's vertex. A near blade is
// four quads and a tip, a far one the tip alone.
@vertex fn grass_vs(@builtin(vertex_index) id: u32, @location(0) root: vec3<f32>, @location(1) size: f32,
                    @location(2) phase: f32, @location(3) variation: f32, @location(4) ground: vec3<f32>) -> GV {
    let vertex = i32(id & 31u);
    let look = id >> 6u;
    let segments = select(5, 1, ((id >> 5u) & 1u) == 1u);
    let body = segments - 1;
    let quad = vertex / 6;
    let corner = vertex - quad * 6;
    var level: f32;
    var side: f32;
    if (quad < body) {
        let up = select(0, 1, corner == 2 || corner == 3 || corner == 5);
        side = select(-1.0, 1.0, corner == 1 || corner == 4 || corner == 5);
        level = f32(quad + up) / f32(segments);
    } else {
        level = select(f32(body) / f32(segments), 1.0, corner == 2);
        side = select(select(0.0, 1.0, corner == 1), -1.0, corner == 0);
    }
    let away = distance(u.cam.xz, root.xz);
    let lod = select(smoothstep(GRASS_LOD_START, GRASS_LOD_END, away), 1.0, segments == 1);
    let near = 1.0 - smoothstep(GRASS_FADE_START, GRASS_FADE_END, away);
    let seed_a = hash1(phase * 12.9898 + variation * 78.233);
    let seed_b = hash1(seed_a * 91.7 + 3.1);
    let seed_c = hash1(seed_b * 47.3 + 7.9);
    let height = tlooks[look].soil.z * size * mix(0.7, 1.3, seed_c) * near;
    let half_width = GRASS_WIDTH * mix(0.8, 1.2, seed_b) * (0.5 + 0.5 * near);
    // Its flat side turns towards the camera, a little off.
    var to_cam = u.cam.xz - root.xz;
    if (dot(to_cam, to_cam) > 1e-6) { to_cam = normalize(to_cam); } else { to_cam = vec2<f32>(0.0, 1.0); }
    let turn = (seed_a - 0.5) * 1.2;
    let cs = vec2<f32>(-to_cam.y, to_cam.x);
    let side_dir = vec2<f32>(cs.x * cos(turn) - cs.y * sin(turn), cs.x * sin(turn) + cs.y * cos(turn));
    // Wind: slow noise rolling across the world, and a flutter.
    let time = tframe.misc.x;
    let wind = normalize(vec2<f32>(1.0, 0.35));
    let wave = cnoise(root.xz * 0.012 - wind * time * 0.6);
    let b = Bend(vec2<f32>(cos(phase), sin(phase)), wind, mix(0.15, 0.45, seed_a) * height, mix(0.0, 0.3, seed_b),
                 (wave * 0.5 + 0.2) * GRASS_WIND * height, sin(time * 1.9 + seed_a * 10.0) * 0.08 * height, lod);
    let width = mix(half_width * (1.0 - 0.45 * level), half_width * (1.0 - level), lod);
    let offset = centre_offset(b, level);
    // Keep the blade roughly its own length as it leans over.
    let rise = level * height;
    let y = sqrt(max(rise * rise - dot(offset, offset) * 0.6, 0.2 * rise * rise));
    let p = vec3<f32>(root.x + offset.x + side_dir.x * side * width, root.y + y, root.z + offset.y + side_dir.y * side * width);
    let h2 = min(level + 0.05, 1.0);
    let o1 = centre_offset(b, h2 - 0.05);
    let o2 = centre_offset(b, h2);
    let side3 = vec3<f32>(side_dir.x, 0.0, side_dir.y);
    var n = cross(side3, vec3<f32>(o2.x - o1.x, 0.05 * height, o2.y - o1.y));
    if (dot(n, n) > 1e-10) { n = normalize(n); } else { n = vec3<f32>(0.0, 1.0, 0.0); }
    if (dot(n, u.cam.xyz - p) < 0.0) { n = -n; }
    var o: GV;
    o.n = normalize(n + side3 * side * 0.6);
    // Patches across the field and a few sun-dried blades.
    let field = cnoise(root.xz * 0.0035) * 0.5 + 0.5;
    let dry = smoothstep(0.78, 1.0, seed_c) * 0.7;
    o.tint = mix(vec3<f32>(1.0), vec3<f32>(1.25, 1.1, 0.55), dry) * mix(0.82, 1.12, field) * variation;
    o.ground = ground;
    o.wp = p;
    o.h = level;
    o.look = look;
    o.pos = clip_of(p);
    return o;
}
fn grass_colour(i: GV) -> vec3<f32> {
    var cell = cell_bits(i.wp);
    for (var k = 0u; k < LIGHT_ROWS; k++) { cell[k] = CELLS_OF(cell[k]); }
    let cookie_px = light_pixel(i.wp, false);
    let l = i.look;
    // Shaded roots rising through the blade's colour to the tip's.
    let g = smoothstep(0.0, 1.0, i.h);
    let blade = select(tlooks[l].grass.rgb, i.ground, tlooks[l].flags3.y != 0u);
    var tip = tlooks[l].grass_tip.rgb;
    if (tlooks[l].flags3.z != 0u) {
        tip = mix(min(blade * 1.3, vec3<f32>(1.0)), vec3<f32>(0.80, 0.78, 0.55), 0.3);
    }
    var albedo: vec3<f32>;
    if (g < 0.5) { albedo = mix(blade * 0.45, blade, g * 2.0); } else { albedo = mix(blade, tip, g * 2.0 - 1.0); }
    albedo *= i.tint;
    let n = normalize(i.n);
    // Leaning towards the ground's, so a field is lit as the land is.
    let lit = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), 0.45));
    let v = normalize(u.cam.xyz - i.wp);
    let occlusion = mix(0.55, 1.0, g);
    var c: vec3<f32>;
    if (tlooks[l].flags2.z != 0u) {
        let sun = normalize(vec3<f32>(0.4, 0.7, 0.3));
        let diffuse = (max(dot(lit, sun), 0.0) + 0.3) / 1.3;
        let through = pow(max(dot(-v, sun), 0.0), 4.0) * 0.45 * g;
        let shine = pow(max(dot(reflect(-sun, n), v), 0.0), 24.0) * 0.12 * g;
        let ambient = mix(GROUND_COLOUR, SKY_COLOUR, (lit.y + 1.0) * 0.5) * 0.3 + u.ambient.xyz;
        c = warmer(albedo * (ambient * occlusion + FIXED_SUN * (diffuse * 0.7 + through)) + FIXED_SUN * shine);
    } else {
        c = albedo * (vec3<f32>(0.1) + u.ambient.xyz) * occlusion;
        // Light Bands step the ground's light, not the blades'.
        c += albedo * terrain_lamps(0.0, cell, i.wp, lit, cookie_px, false, 0);
        c += albedo * classic_sun(i.wp, lit) * occlusion;
    }
    return mix(c, u.fog_col.rgb, fog_amount(i.wp));
}
@fragment fn grass_fs(i: GV) -> @location(0) vec4<f32> { return vec4<f32>(grass_colour(i), 1.0); }
@fragment fn grass_fs_hd(i: GV) -> HdOut {
    return HdOut(vec4<f32>(display_to_scene(grass_colour(i)), 1.0), vec4<f32>(0.5, 0.5, 1.0, 1.0));
}
