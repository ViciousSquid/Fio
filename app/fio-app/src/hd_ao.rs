//! Advanced's ambient occlusion (`postfx.py`: `AO_FRAG`, `AO_BLUR_FRAG`):
//! scalable ambient obscurance (McGuire et al.) from the depth buffer at
//! half the frame's size, then a depth-aware 3x3 blur. The resolve pass
//! (`hd_ssr.rs`) applies it to the opaque frame. Drawn by `hd_post.rs`.
//!
//! The shaders work in GL's conventions (uv and `gl_FragCoord` from the
//! bottom left), as Python's do, so each pixel takes the same taps and the
//! same dither: `hd_post::POST_COMMON` converts where a texture is read.

pub const AO_WGSL: &str = r#"
// AO_FRAG: how much of the hemisphere above each pixel nearby geometry
// covers. Red: the occlusion; green: how far the pixel is (the blur weighs
// by it), the sky farthest.
@fragment fn ao_fs(i: FO) -> @location(0) vec4<f32> {
    let uv = gl_uv(i);
    let depth = depth_at(uv);
    if (depth >= 0.999999) { return vec4<f32>(1.0, 60000.0, 0.0, 1.0); }
    let p = view_pos(uv, depth);
    let px = u.size.zw;
    // The surface normal from the depth buffer: the shorter of the two
    // differences on each axis, so an edge does not bend it.
    let l = p - view_at(uv - vec2<f32>(px.x, 0.0));
    let r = view_at(uv + vec2<f32>(px.x, 0.0)) - p;
    let d = p - view_at(uv - vec2<f32>(0.0, px.y));
    let up = view_at(uv + vec2<f32>(0.0, px.y)) - p;
    let dx = select(r, l, abs(l.z) < abs(r.z));
    let dy = select(up, d, abs(d.z) < abs(up.z));
    let n = normalize(cross(dx, dy));
    let radius = u.ao.x;
    let reach = min(u.ao.w * radius / max(-p.z, 1.0), 96.0);
    if (reach < 1.5) { return vec4<f32>(1.0, min(-p.z, 60000.0), 0.0, 1.0); }
    let spin = dither(gl_frag(i, u.half.y)) * 6.2831853;
    var total = 0.0;
    let taps = clamp(i32(u.half.z), 4, 16);
    // The taps wind a spiral, each a fixed turn on from the last.
    var dir = vec2<f32>(cos(spin), sin(spin));
    dir = vec2<f32>(dir.x * u.turn.z - dir.y * u.turn.w, dir.x * u.turn.w + dir.y * u.turn.z);
    for (var k = 0; k < 16; k++) {
        if (k >= taps) { break; }
        let t = (f32(k) + 0.5) / f32(taps);
        let tuv = uv + dir * (t * reach) * px;
        dir = vec2<f32>(dir.x * u.turn.x - dir.y * u.turn.y, dir.x * u.turn.y + dir.y * u.turn.x);
        let v = view_at(tuv) - p;
        let vv = dot(v, v);
        let vn = dot(v, n);
        let f = max(radius * radius - vv, 0.0);
        total += f * f * f * max((vn - u.ao.y) / (vv + 0.01), 0.0);
    }
    let r6 = radius * radius * radius * radius * radius * radius;
    var ao = max(0.0, 1.0 - total * u.ao.z * 5.0 / (r6 * f32(taps)));
    // Fade out where the depth buffer is too coarse to trust.
    ao = mix(ao, 1.0, smoothstep(2500.0, 5000.0, -p.z));
    return vec4<f32>(ao, min(-p.z, 60000.0), 0.0, 1.0);
}
// AO_BLUR_FRAG: removes the per-pixel rotation's noise without bleeding
// across edges. Taps in Python's order (GL rows, bottom up).
@fragment fn ao_blur_fs(i: FO) -> @location(0) vec4<f32> {
    let here = vec2<i32>(i.pos.xy);
    let last = vec2<i32>(textureDimensions(t0)) - 1;
    let centre = textureLoad(t0, here, 0).rg;
    if (centre.g >= 59999.0) { return vec4<f32>(1.0); }
    var total = centre.r;
    var weight = 1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            if (x == 0 && y == 0) { continue; }
            let tap = textureLoad(t0, clamp(here + vec2<i32>(x, -y), vec2<i32>(0), last), 0).rg;
            let w = 1.0 / (1.0 + abs(tap.g - centre.g) * 0.25);
            total += tap.r * w;
            weight += w;
        }
    }
    let ao = total / weight;
    return vec4<f32>(ao, ao, ao, 1.0);
}
"#;

/// `_postfx_resolve`'s occlusion uniforms: `uParams` (radius, bias,
/// intensity, the radius in pixels at unit distance) and `uTurn` (the turn
/// between two taps and half of it), for `taps` samples and a projection
/// whose `P11` is `p11`, on a frame `height` pixels high.
pub fn params(taps: u32, p11: f32, height: u32) -> ([f32; 4], [f32; 4]) {
    let radius = fio_app::hd::AO_RADIUS;
    let turn = 2.0 * std::f64::consts::PI * 5.0 / taps as f64;
    (
        [radius as f32, (radius * 0.04) as f32, 1.0, (p11 as f64 * height as f64 * 0.5) as f32],
        [turn.cos() as f32, turn.sin() as f32, (turn * 0.5).cos() as f32, (turn * 0.5).sin() as f32],
    )
}
