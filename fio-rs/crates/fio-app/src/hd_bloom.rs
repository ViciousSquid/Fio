//! Advanced's bloom (`postfx.py`: `BLOOM_DOWN_FRAG`, `BLOOM_UP_FRAG`,
//! `_postfx_bloom_chain`): the bright part of the finished HDR frame at a
//! quarter of its size, each level at half the one before (13 taps,
//! Jimenez), then back up, each level added to the next larger one. The
//! compose pass adds the top level times `bloom * BLOOM_GAIN`. Also the sun's
//! shafts (`SHAFTS_FRAG`), the compose pass's other addition. Drawn by
//! `hd_post.rs`.
//!
//! The first level's four taps are bilinear reads of Python's
//! gamma-encoded frame, then decoded: read here as bilinear reads of
//! encoded texels (`enc_bilinear`), so the threshold sees Python's values.

pub const BLOOM_WGSL: &str = r#"
// fioTap of the first level: decode, threshold with a soft knee, and keep
// a single very bright pixel from flickering through the chain.
fn bloom_tap(uv: vec2<f32>) -> vec3<f32> {
    var c = to_lin(enc_bilinear(uv));
    let brightness = max(c.r, max(c.g, c.b));
    let thr = u.bloom.x;
    let knee = u.bloom.y;
    var soft = clamp(brightness - thr + knee, 0.0, 2.0 * knee);
    soft = soft * soft / (4.0 * knee + 1e-4);
    c *= max(soft, brightness - thr) / max(brightness, 1e-4);
    c /= 1.0 + dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)) * 0.04;
    return c;
}
// The first level, a quarter of the frame's size: each pixel is the mean of
// the sixteen texels under it, in four filtered taps.
@fragment fn bloom_down0_fs(i: FO) -> @location(0) vec4<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(t0));
    let sum = bloom_tap(i.uv + t) + bloom_tap(i.uv - t)
            + bloom_tap(i.uv + vec2<f32>(t.x, -t.y)) + bloom_tap(i.uv + vec2<f32>(-t.x, t.y));
    return vec4<f32>(max(sum * 0.25, vec3<f32>(0.0)), 1.0);
}
fn btap(uv: vec2<f32>) -> vec3<f32> { return textureSampleLevel(t0, lin, uv, 0.0).rgb; }
@fragment fn bloom_down_fs(i: FO) -> @location(0) vec4<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(t0));
    let uv = i.uv;
    // GL's rows run the other way: +y here is -y there, so the taps are
    // named (and summed) as Python names them.
    let tt = vec2<f32>(t.x, -t.y);
    let a = btap(uv + tt * vec2<f32>(-2.0, 2.0));
    let b = btap(uv + tt * vec2<f32>(0.0, 2.0));
    let c = btap(uv + tt * vec2<f32>(2.0, 2.0));
    let d = btap(uv + tt * vec2<f32>(-2.0, 0.0));
    let e = btap(uv);
    let f = btap(uv + tt * vec2<f32>(2.0, 0.0));
    let g = btap(uv + tt * vec2<f32>(-2.0, -2.0));
    let h = btap(uv + tt * vec2<f32>(0.0, -2.0));
    let k = btap(uv + tt * vec2<f32>(2.0, -2.0));
    let j = btap(uv + tt * vec2<f32>(-1.0, 1.0));
    let kk = btap(uv + tt * vec2<f32>(1.0, 1.0));
    let l = btap(uv + tt * vec2<f32>(-1.0, -1.0));
    let m = btap(uv + tt * vec2<f32>(1.0, -1.0));
    let sum = e * 0.125 + (a + c + g + k) * 0.03125 + (b + d + f + h) * 0.0625
            + (j + kk + l + m) * 0.125;
    return vec4<f32>(max(sum, vec3<f32>(0.0)), 1.0);
}
// BLOOM_UP_FRAG: a 3x3 tent of the smaller level, added (blend one, one)
// to the larger.
@fragment fn bloom_up_fs(i: FO) -> @location(0) vec4<f32> {
    let t0s = 1.0 / vec2<f32>(textureDimensions(t0));
    let t = vec2<f32>(t0s.x, -t0s.y);
    let uv = i.uv;
    var sum = btap(uv) * 4.0;
    sum += (btap(uv + vec2<f32>(t.x, 0.0)) + btap(uv - vec2<f32>(t.x, 0.0))
          + btap(uv + vec2<f32>(0.0, t.y)) + btap(uv - vec2<f32>(0.0, t.y))) * 2.0;
    sum += btap(uv + t) + btap(uv - t) + btap(uv + vec2<f32>(t.x, -t.y)) + btap(uv + vec2<f32>(-t.x, t.y));
    return vec4<f32>(sum / 16.0, 1.0);
}
// SHAFTS_FRAG: how much open sky lies between each pixel and the sun on
// screen (a radial march through the depth buffer, at half size).
@fragment fn shafts_fs(i: FO) -> @location(0) vec4<f32> {
    let uv0 = gl_uv(i);
    let sun = u.sun;
    let to_sun = sun.xy - uv0;
    let delta = to_sun / 28.0;
    var uv = uv0 + delta * dither(gl_frag(i, u.half.y));
    // The weight of a step, a Gaussian along the line, kept by two
    // multiplies a step.
    let off = (uv - sun.xy) * vec2<f32>(sun.w, 1.0);
    let step_ = delta * vec2<f32>(sun.w, 1.0);
    let b = dot(off, step_);
    let c = dot(step_, step_);
    var w = exp(-9.0 * dot(off, off));
    var r = exp(-9.0 * (2.0 * b + c)) * 0.955;
    let k = exp(-18.0 * c);
    var light = 0.0;
    for (var s = 0; s < 28; s++) {
        let open = step(0.999999, depth_at(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0))));
        light += open * w;
        w *= r;
        r *= k;
        uv += delta;
    }
    let here = (uv0 - sun.xy) * vec2<f32>(sun.w, 1.0);
    let glow = light / 28.0 * sun.z * exp(-dot(here, here) * 1.6);
    return vec4<f32>(glow, glow, glow, 1.0);
}
"#;

/// The bloom chain's level sizes for a `w`x`h` frame (`_postfx_allocate`):
/// a quarter, then halves, at most `BLOOM_LEVELS`, stopping at 1x1.
pub fn level_sizes(w: u32, h: u32) -> Vec<[u32; 2]> {
    let (mut w, mut h) = (w, h);
    let mut out = Vec::new();
    for level in 0..fio_app::hd::BLOOM_LEVELS {
        let shrink = if level == 0 { 4 } else { 2 };
        w = (w / shrink).max(1);
        h = (h / shrink).max(1);
        out.push([w, h]);
        if w == 1 && h == 1 {
            break;
        }
    }
    out
}

/// `_postfx_sun_on_screen`: the sun on screen (GL uv) and how strongly its
/// shafts show, or `None` behind the view. `view_dir` is the direction to
/// the sun in view space; `p00`, `p11` the projection's scales.
pub fn sun_on_screen(view_dir: [f64; 3], p00: f64, p11: f64) -> Option<([f64; 2], f64)> {
    if view_dir[2] > -0.05 {
        return None;
    }
    let w = -view_dir[2];
    if w.abs() < 1e-6 {
        return None;
    }
    let uv = [p00 * view_dir[0] / w * 0.5 + 0.5, p11 * view_dir[1] / w * 0.5 + 0.5];
    // Fades as the sun leaves the frame.
    let away = (uv[0] - 0.5).abs().max((uv[1] - 0.5).abs());
    let strength = (1.0 - (away - 0.5).max(0.0) / 0.6).max(0.0);
    Some((uv, strength))
}

#[cfg(test)]
mod tests {
    #[test]
    fn levels_as_python() {
        assert_eq!(super::level_sizes(1280, 800), vec![[320, 200], [160, 100], [80, 50], [40, 25], [20, 12]]);
        assert_eq!(super::level_sizes(8, 8), vec![[2, 2], [1, 1]]);
    }

    #[test]
    fn sun_behind_and_ahead() {
        assert!(super::sun_on_screen([0.0, 0.0, 1.0], 1.0, 1.0).is_none());
        let (uv, s) = super::sun_on_screen([0.0, 0.0, -1.0], 1.0, 1.0).unwrap();
        assert_eq!((uv, s), ([0.5, 0.5], 1.0));
        // uv.x 1.5: half a frame out, a sixth of the way from gone.
        let (uv, s) = super::sun_on_screen([1.0, 0.0, -1.0], 2.0, 2.0).unwrap();
        assert_eq!(uv, [1.5, 0.5]);
        assert!((s - (1.0 - 0.5 / 0.6)).abs() < 1e-12);
    }
}
