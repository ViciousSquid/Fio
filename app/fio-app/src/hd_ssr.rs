//! Advanced's resolve pass (`postfx.py`: `RESOLVE_FRAG`): the ambient
//! occlusion (`hd_ao.rs`) and screen-space reflections onto the opaque
//! frame, before anything blended is drawn over it. A surface smooth enough
//! to show a picture (`fs_hd` marked it: alpha below 0.97, its reflectance)
//! is traced through the depth buffer; where the ray finds nothing, it
//! takes the environment (indoors, the map's dim ambient: the fallbacks
//! `uIndoor` / `uFallback`). Drawn by `hd_post.rs`.
//!
//! Python's frame is gamma-encoded; Rust's holds linear light. What Python
//! reads through a filter (a reflection's blurrier levels of the frame) is
//! filtered here in the encoded space too, so the result is Python's: the
//! frame's mip chain (`glGenerateMipmap` on the encoded frame, levels 1 to
//! `REFLECTION_MAX_LOD`) is made by `mip_fs` and holds encoded colour, and
//! level 0 is read with a bilinear filter of encoded texels (`enc_bilinear`).

pub const SSR_WGSL: &str = r#"
// glGenerateMipmap's next level: a bilinear read at the middle of each
// texel of the level (a blit). From the frame itself, encoded first.
@fragment fn mip0_fs(i: FO) -> @location(0) vec4<f32> {
    return vec4<f32>(enc_bilinear(i.uv), 1.0);
}
@fragment fn mip_fs(i: FO) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSampleLevel(t0, lin, i.uv, 0.0).rgb, 1.0);
}
// The frame at `lod` (GL uv), linear: level 0 from the frame, the levels
// below from the chain, blended between two levels as a trilinear read is.
fn colour_lod(uv: vec2<f32>, lod: f32) -> vec3<f32> {
    let w = vec2<f32>(uv.x, 1.0 - uv.y);
    let low = textureSampleLevel(t4, lin, w, max(lod - 1.0, 0.0)).rgb;
    if (lod >= 1.0) { return to_lin(low); }
    return to_lin(mix(enc_bilinear(w), low, lod));
}
// fioEnvUV: equirectangular lookup.
fn env_uv(d: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(atan2(d.x, -d.z) / (2.0 * 3.14159265358979) + 0.5,
                     0.5 - asin(clamp(d.y, -1.0, 1.0)) / 3.14159265358979);
}
fn unpack_normal(p: vec2<f32>) -> vec3<f32> {
    let o = p * 2.0 - 1.0;
    var n = vec3<f32>(o, 1.0 - abs(o.x) - abs(o.y));
    let t = max(-n.z, 0.0);
    n.x += select(t, -t, n.x >= 0.0);
    n.y += select(t, -t, n.y >= 0.0);
    return normalize(n);
}
fn env_brdf(f0: vec3<f32>, rough: f32, nov: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = rough * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * nov)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + vec3<f32>(ab.y);
}
// fioTrace: the frame's colour where the reflected ray meets it (rgb,
// linear) and a confidence (a): a march through the depth buffer with a
// growing stride, then a bisection. Clip x, y and w only (the projection
// has no shear): x = P00 vx, y = P11 vy, w = -vz.
fn trace(origin: vec3<f32>, dir: vec3<f32>, rough: f32, frag: vec2<f32>) -> vec4<f32> {
    let clip_o = vec3<f32>(origin.xy * u.proj.xy, -origin.z);
    let clip_d = vec3<f32>(dir.xy * u.proj.xy, -dir.z);
    var stride = max(2.0, -origin.z * 0.012);
    var s = stride * (0.6 + dither(frag));
    var prev = 0.0;
    let steps = i32(u.resolve2.y);
    for (var i = 0; i < 48; i++) {
        if (i >= steps) { break; }
        let pz = origin.z + dir.z * s;
        if (pz > -0.2) { break; }
        let c = clip_o + clip_d * s;
        let uv = c.xy / c.z * 0.5 + 0.5;
        if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0) { break; }
        let d = depth_at(uv);
        if (d < 0.999999) {
            let gap = view_pos(uv, d).z - pz;
            if (gap > 0.0 && gap < max(stride * 2.5, 12.0)) {
                var lo = prev;
                var hi = s;
                for (var j = 0; j < 6; j++) {
                    let mid = (lo + hi) * 0.5;
                    let mc = clip_o + clip_d * mid;
                    let muv = mc.xy / mc.z * 0.5 + 0.5;
                    if (view_at(muv).z > origin.z + dir.z * mid) { hi = mid; } else { lo = mid; }
                }
                let hc = clip_o + clip_d * hi;
                let huv = hc.xy / hc.z * 0.5 + 0.5;
                let edge = smoothstep(vec2<f32>(0.0), vec2<f32>(0.06), huv)
                         * smoothstep(vec2<f32>(0.0), vec2<f32>(0.06), vec2<f32>(1.0) - huv);
                let fade = edge.x * edge.y
                         * (1.0 - smoothstep(u.resolve2.y - 10.0, u.resolve2.y, f32(i)));
                // A rougher surface reflects a wider cone: a blurrier level
                // of the frame, the farther the hit the blurrier.
                let cone = rough * rough * hi * u.proj.y / max(-origin.z - dir.z * hi, 1.0);
                let lod = clamp(log2(1.0 + cone * 600.0), 0.0, u.resolve.w);
                return vec4<f32>(colour_lod(huv, lod), fade);
            }
        }
        prev = s;
        s += stride;
        stride *= 1.16;
    }
    return vec4<f32>(0.0);
}
// RESOLVE_FRAG. t0 the opaque frame (linear), t1 the surfaces' data
// (normal, sky light, roughness), t2 the blurred occlusion, t3 the
// environment map, t4 the frame's mip chain.
@fragment fn resolve_fs(i: FO) -> @location(0) vec4<f32> {
    let here = vec2<i32>(i.pos.xy);
    let colour = textureLoad(t0, here, 0);
    let uvw = i.uv;
    let ao = mix(1.0, textureSampleLevel(t2, lin, uvw, 0.0).r, u.resolve.x);
    // Only a surface smooth enough to show a picture is marked (alpha) for
    // a reflection from here; everything else is the occlusion alone, or
    // nothing at all.
    let reflects = colour.a < 0.97 && u.resolve.y > 0.5;
    if (!reflects && ao > 0.996) { return colour; }
    var lin_c = colour.rgb;
    // Occlusion is of the sky's light; what the sun lights directly keeps
    // most of its brightness.
    let luma = dot(lin_c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let keep = mix(ao, 1.0, smoothstep(0.5, 2.5, luma) * 0.65);
    if (!reflects) { return vec4<f32>(lin_c * keep, colour.a); }
    lin_c *= keep;
    let uv = gl_uv(i);
    let depth = depth_at(uv);
    if (depth >= 0.999999) { return colour; }
    let data = textureLoad(t1, here, 0);
    let rough = data.a;
    let p = view_pos(uv, depth);
    let to_point = normalize(p);
    let nw = unpack_normal(data.xy);
    let n = normalize(vec3<f32>(dot(u.right.xyz, nw), dot(u.up.xyz, nw), -dot(u.fwd.xyz, nw)));
    let r = reflect(to_point, n);
    let world = u.right.xyz * r.x + u.up.xyz * r.y - u.fwd.xyz * r.z;
    let nov = max(dot(n, -to_point), 1e-3);
    let brdf = env_brdf(vec3<f32>(colour.a), rough, nov);
    var seen = mix(u.fallback.rgb,
                   textureSampleLevel(t3, rep, env_uv(world), rough * u.resolve.z).rgb * u.resolve2.z,
                   select(smoothstep(-0.05, 0.45, world.y), 1.0, u.resolve2.x > 0.5));
    // data.z: how much of the sky's light reaches the surface at all.
    if (u.resolve2.x < 0.5) { seen = mix(u.indoor.rgb, seen, data.z); }
    if (max(brdf.r, max(brdf.g, brdf.b)) > 0.006) {
        let hit = trace(p + n * max(0.25, -p.z * 0.002), r, rough, gl_frag(i, u.size.y));
        seen = mix(seen, min(hit.rgb, vec3<f32>(6.0)), hit.a * (1.0 - smoothstep(0.22, 0.5, rough)));
    }
    lin_c += seen * brdf * mix(1.0, ao, 0.7);
    return vec4<f32>(lin_c, colour.a);
}
"#;

/// How many levels the frame's mip chain has below level 0 for a `w`x`h`
/// frame: `min(REFLECTION_MAX_LOD, floor(log2(max(w, h))))`, at least one.
pub fn chain_levels(w: u32, h: u32) -> u32 {
    let levels = 31 - w.max(h).max(1).leading_zeros();
    levels.min(fio_app::hd::REFLECTION_MAX_LOD).max(1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn chain_levels_as_python() {
        // math.floor(math.log2(max(w, h))), capped at 6.
        assert_eq!(super::chain_levels(1280, 800), 6);
        assert_eq!(super::chain_levels(40, 30), 5);
        assert_eq!(super::chain_levels(8, 8), 3);
    }
}
