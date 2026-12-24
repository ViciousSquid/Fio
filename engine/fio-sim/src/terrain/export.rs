//! A terrain's ground as a heightmap image (Rust-only): black where it is
//! lowest, white where it is highest, a pixel for each sculpt cell. With
//! sculpt, cuts and steps, as it is walked on.

use super::Terrain;

/// Pixels to a side, at most.
const MOST: usize = 4097;

pub struct HeightImage {
    /// Greyscale, 16 bits a pixel.
    pub png: Vec<u8>,
    pub size: [usize; 2],
    /// The heights of black and of white.
    pub range: [f64; 2],
}

/// The first row is the lowest Z, its first pixel the lowest X, as a loaded
/// heightmap lies; the outer pixels are on the terrain's edges.
pub fn height_image(t: &Terrain) -> Result<HeightImage, String> {
    let r = t.authored_rect();
    let side = |span: f64| ((span / t.sculpt_grid_resolution).round() as usize + 1).clamp(2, MOST);
    let (w, h) = (side(r[1] - r[0]), side(r[3] - r[2]));
    let at = |i: usize, n: usize, lo: f64, hi: f64| (lo + (hi - lo) * i as f64 / (n - 1) as f64).min(hi - 0.01);
    let rows: Vec<usize> = (0..h).collect();
    let rows = fio_par::map(&rows, 8, |&j| {
        let z = at(j, h, r[2], r[3]);
        (0..w).map(|i| t.height_at_safe(at(i, w, r[0], r[1]), z).unwrap_or(f64::NAN)).collect::<Vec<f64>>()
    });
    // (`min` and `max` pass over what is not a number.)
    let all = || rows.iter().flatten().copied();
    let (low, high) = (all().fold(f64::INFINITY, f64::min), all().fold(f64::NEG_INFINITY, f64::max));
    if !low.is_finite() || !high.is_finite() {
        return Err("the terrain has no ground".into());
    }
    let span = if high > low { high - low } else { 1.0 };
    let gray = |y: f64| if y.is_nan() { 0 } else { ((y - low) / span * 65535.0).round() as u16 };
    let image = image::ImageBuffer::<image::Luma<u16>, _>::from_vec(w as u32, h as u32, all().map(gray).collect::<Vec<u16>>());
    let mut png = std::io::Cursor::new(Vec::new());
    let image = image.ok_or("the image is too large")?;
    image.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(HeightImage { png: png.into_inner(), size: [w, h], range: [low, high] })
}
