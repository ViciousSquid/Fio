//! A panorama scaled to 64 x 32, and the sky light the Advanced renderer
//! measures of it.

/// A sky of one colour lights every way alike, by its brightness; a bright
/// upper half lights from above.
#[test]
fn a_panorama_lights_as_bright_as_it_is() {
    let sky = |top: [u8; 3], bottom: [u8; 3]| {
        let rgb: Vec<u8> = (0..64 * 32).flat_map(|i| if i < 64 * 16 { top } else { bottom }).collect();
        fio_app::sky::irradiance_of_pixels(&rgb, 64, 32)
    };
    let even = sky([255; 3], [255; 3]);
    for l in even.iter().flatten() {
        assert!((l - even[0][0]).abs() < 0.02 * even[0][0], "{even:?}");
    }
    let grey = sky([128; 3], [128; 3]);
    let linear = (128.0f64 / 255.0).powf(2.2);
    assert!((grey[0][0] / even[0][0] - linear).abs() < 1e-6);
    let day = sky([90, 140, 255], [20; 3]);
    let [up, side, down, _] = day;
    assert!(up[2] > up[0] && up[2] > 1.5 * side[2] && side[2] > 1.5 * down[2], "{day:?}");
}

/// The scaling itself, on a picture held exactly: noise, 300 x 170 -> 64 x
/// 32, by the weighted sum of its bytes; and a plain one stays plain.
#[test]
fn bicubic_scales_known_pixels() {
    let plain = fio_app::pil_resize::bicubic_rgb(&[9, 200, 77, 255].repeat(300 * 170), 300, 170, 64, 32);
    assert_eq!(plain, [9, 200, 77].repeat(64 * 32));
    let (w, h) = (300u32, 170u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut x = 12345u32;
    for (i, v) in rgba.iter_mut().enumerate() {
        x = x.wrapping_mul(1103515245).wrapping_add(12345);
        *v = ((i as u32 * 7 + (x >> 16)) & 255) as u8;
    }
    let out = fio_app::pil_resize::bicubic_rgb(&rgba, w, h, 64, 32);
    let sum: u64 = out.iter().enumerate().map(|(i, &v)| (i as u64 + 1) * v as u64).sum();
    assert_eq!(sum, 2403721271);
}
