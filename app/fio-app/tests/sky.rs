//! The sky against the Python oracle (`diff/python/emit_sky_fixtures.py`):
//! each shipped panorama decoded, scaled to 64 x 32 as Pillow scales it
//! (`_sky_measure`), and the sky light the Advanced renderer measures of
//! it (`hd_graphics.panorama_irradiance`).

use fio_json::Value;

fn unbase64(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => 255,
    };
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for &c in s.as_bytes() {
        let v = val(c);
        if v == 255 {
            continue;
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn hex_f64(s: &str) -> f64 {
    // float.hex(): [-]0x1.<hex>p<exp> or 0x0.0p+0
    let (neg, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
    let s = s.strip_prefix("0x").unwrap();
    let (mant, exp) = s.split_once('p').unwrap();
    let (int, frac) = mant.split_once('.').unwrap_or((mant, ""));
    let mut m = u64::from_str_radix(int, 16).unwrap() as f64;
    let mut scale = 1.0 / 16.0;
    for c in frac.chars() {
        m += c.to_digit(16).unwrap() as f64 * scale;
        scale /= 16.0;
    }
    let v = m * 2f64.powi(exp.parse().unwrap());
    if neg {
        -v
    } else {
        v
    }
}

#[test]
fn panoramas_scale_and_measure_as_python() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read(format!("{root}/tests/diff/fixtures/sky/panoramas.json")).unwrap();
    let fixture = fio_json::parse_bytes(&text).unwrap();
    let mut report = Vec::new();
    for p in fixture.as_array().unwrap() {
        let path = p.get("path").and_then(Value::as_str).unwrap();
        let bytes = std::fs::read(format!("{root}/{path}")).unwrap();
        let img = image::load_from_memory(&bytes).unwrap().into_rgba8();
        let (w, h) = img.dimensions();
        let small = fio_app::pil_resize::bicubic_rgb(img.as_raw(), w, h, 64, 32);
        let want_small = unbase64(p.get("small_rgb").and_then(Value::as_str).unwrap());
        assert_eq!(small.len(), want_small.len());
        let off = small.iter().zip(&want_small).filter(|(a, b)| a != b).count();
        let worst = small.iter().zip(&want_small).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        // The scaling and the measure, from Python's own scaled pixels:
        // exact.
        let light = fio_app::sky::irradiance_of_pixels(&want_small, 64, 32);
        let want: Vec<Vec<f64>> = p
            .get("light")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|c| c.as_array().unwrap().iter().map(|v| hex_f64(v.as_str().unwrap())).collect())
            .collect();
        // The sums are in NumPy's order; what is left is NumPy's own
        // vectorised `** 2.2`, which rounds 8 of the 256 byte values one
        // unit differently from libm's `pow` on this machine: a few units
        // in the last place at most.
        for k in 0..4 {
            for c in 0..3 {
                let ulps = (light[k][c].to_bits() as i64 - want[k][c].to_bits() as i64).abs();
                assert!(ulps <= 8, "{path}: light[{k}][{c}] {} vs {} ({ulps} units apart)", light[k][c], want[k][c]);
            }
        }
        // From Rust's own decode: the measure within what the decoders'
        // differences make of it.
        let mine = fio_app::sky::irradiance_of_pixels(&small, 64, 32);
        let mut rel = 0.0f64;
        for k in 0..4 {
            for c in 0..3 {
                rel = rel.max((mine[k][c] - want[k][c]).abs() / want[k][c].abs().max(1e-6));
            }
        }
        report.push(format!("{path}: {off} of {} scaled bytes differ (at most {worst}), light within {:.2e}", small.len(), rel));
        assert!(rel < 0.02, "{path}: {rel}");
    }
    println!("{}", report.join("\n"));
}

/// Pillow's resize itself, on a picture both sides hold exactly (no image
/// decoder between): noise, 300 x 170 -> 64 x 32.
#[test]
fn bicubic_matches_pillows_fixed_point_on_known_pixels() {
    let (w, h) = (300u32, 170u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut x = 12345u32;
    for (i, v) in rgba.iter_mut().enumerate() {
        x = x.wrapping_mul(1103515245).wrapping_add(12345);
        *v = ((i as u32 * 7 + (x >> 16)) & 255) as u8;
    }
    let out = fio_app::pil_resize::bicubic_rgb(&rgba, w, h, 64, 32);
    // A digest of the bytes Pillow gives for the same input
    // (`Image.frombytes("RGBA", (300, 170), data).convert("RGB").resize((64, 32))`).
    let sum: u64 = out.iter().enumerate().map(|(i, &v)| (i as u64 + 1) * v as u64).sum();
    assert_eq!(sum, PILLOW_DIGEST, "Pillow's weighted byte sum");
}

const PILLOW_DIGEST: u64 = 2403721271;
