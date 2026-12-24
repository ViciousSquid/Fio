//! Reading picture files, which may be a stranger's (Rust only). A few
//! hundred bytes can say that they are a picture of gigabytes, or a GIF of a
//! million frames: what is past these limits is as a file that is damaged.

use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::sync::{Mutex, MutexGuard};

/// The most pixels: a sky of 16384 by 8192, 512 MB as RGBA.
pub const MAX_PIXELS: u64 = 16_384 * 8_192;
/// The most pixels that all of a GIF's frames are drawn on, a small one
/// counted as [`SMALL_FRAME`]: over a minute of 1920 by 1080 at 60 a second.
const MAX_FILM: u64 = 1 << 33;
const SMALL_FRAME: u64 = 1 << 16;

fn pixels((w, h): (u32, u32)) -> u64 {
    u64::from(w) * u64::from(h)
}

/// What the pictures kept decoded may take together, in bytes: besides a
/// map's textures, which have a limit of their own, those of screens,
/// cutscenes, decals and fires. (One picture takes 512 MB at most.)
pub const MOST_HELD: usize = 2 << 30;

/// The bytes held, and the lines for the console nobody has taken yet.
static HOLD: Mutex<(usize, Vec<String>)> = Mutex::new((0, Vec::new()));

fn ledger() -> MutexGuard<'static, (usize, Vec<String>)> {
    HOLD.lock().unwrap_or_else(|e| e.into_inner())
}

/// Room for the pixels of a decoded picture, given back when this is dropped.
#[derive(Debug)]
pub struct Held(usize);

impl Drop for Held {
    fn drop(&mut self) {
        ledger().0 -= self.0;
    }
}

/// Room for a picture of `bytes` that is to be kept. `None`: there is none
/// left, which the console is told, and the picture is to be let go.
pub fn hold(bytes: usize) -> Option<Held> {
    let mut l = ledger();
    if l.0.saturating_add(bytes) > MOST_HELD {
        l.1.push(format!("A picture of {} MB is left out: those of screens, cutscenes, decals and fires may take {} MB together", bytes.div_ceil(1 << 20), MOST_HELD >> 20));
        return None;
    }
    l.0 += bytes;
    Some(Held(bytes))
}

/// Have the console told `line` (once, however often it is said meanwhile).
pub fn tell(line: String) {
    let told = &mut ledger().1;
    if !told.contains(&line) {
        told.push(line);
    }
}

/// The lines for the console since the last call.
pub fn told() -> Vec<String> {
    std::mem::take(&mut ledger().1)
}

/// Taken while the largest pictures are decoded and scaled (one of `files`
/// has over 32 million pixels, 128 MB): one at a time, whatever the cores.
pub fn one_at_a_time(files: &[&[u8]]) -> Option<MutexGuard<'static, ()>> {
    static ONE: Mutex<()> = Mutex::new(());
    let large = |b: &&[u8]| {
        let size = ImageReader::new(Cursor::new(*b)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
        size.is_some_and(|s| pixels(s) > 1 << 25)
    };
    files.iter().any(large).then(|| ONE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The picture in `bytes`; a GIF's first frame.
pub fn load(bytes: &[u8]) -> Result<DynamicImage, String> {
    read(bytes, None)
}

/// The same of a file that does not say what it is (a TGA).
pub fn load_as(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, String> {
    read(bytes, Some(format))
}

fn read(bytes: &[u8], format: Option<ImageFormat>) -> Result<DynamicImage, String> {
    let said = |e: image::ImageError| e.to_string();
    let format = format.map_or_else(|| image::guess_format(bytes), Ok).map_err(said)?;
    let reader = || ImageReader::with_format(Cursor::new(bytes), format);
    let size = reader().into_dimensions().map_err(said)?;
    if pixels(size) > MAX_PIXELS {
        return Err(format!("it is too large: {} by {}", size.0, size.1));
    }
    reader().decode().map_err(said)
}

/// A GIF's frames, each drawn whole; an error is where the file is damaged.
/// They end early when there is more of them than anybody would look at.
pub fn gif_frames(bytes: &[u8]) -> Option<impl Iterator<Item = Result<Frame, String>> + '_> {
    let mut decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
    let each = pixels(decoder.dimensions());
    // (A frame may say that it is larger than the picture.)
    decoder.set_limits(Limits::default()).ok()?;
    let most = MAX_FILM / each.max(SMALL_FRAME);
    (each <= MAX_PIXELS).then(|| decoder.into_frames().take(most as usize).map(|f| f.map_err(|e| e.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GIF of `size`, with `frames` of one pixel each saying they are `of`.
    fn gif(size: (u16, u16), of: (u16, u16), frames: usize) -> Vec<u8> {
        let mut b = b"GIF89a".to_vec();
        b.extend([size.0.to_le_bytes(), size.1.to_le_bytes()].concat());
        b.extend([0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
        for _ in 0..frames {
            b.extend([0x2C, 0, 0, 0, 0]);
            b.extend([of.0.to_le_bytes(), of.1.to_le_bytes()].concat());
            b.extend([0, 2, 2, 0x44, 1, 0]);
        }
        b.push(0x3B);
        b
    }

    /// The most memory this program has held, in MB.
    fn peak() -> usize {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
        line.and_then(|l| l.trim().trim_end_matches("kB").trim().parse::<usize>().ok()).unwrap_or(0) / 1024
    }

    #[test]
    fn what_is_held_has_an_end_and_is_given_back() {
        let half = hold(MOST_HELD / 2 + 1).unwrap();
        assert!(hold(MOST_HELD / 2 + 1).is_none());
        assert!(told().iter().any(|l| l.contains("1025 MB is left out")));
        drop(half);
        assert!(hold(MOST_HELD / 2 + 1).is_some());
        tell("x".into());
        tell("x".into());
        assert_eq!(told(), ["x"]);
    }

    #[test]
    fn a_picture_that_says_it_is_vast_is_refused() {
        let had = peak();
        let mut png = Vec::new();
        image::GrayImage::new(1, 1).write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
        let whole = png.clone();
        assert!(load(&whole).is_ok());
        for (w, h) in [(65_535u32, 65_535u32), (20_000, 20_000), (u32::MAX, 1), (0, 5)] {
            png.clone_from(&whole);
            png[16..20].copy_from_slice(&w.to_be_bytes());
            png[20..24].copy_from_slice(&h.to_be_bytes());
            let sum = fio_format::crc32::crc32(&png[12..29]);
            png[29..33].copy_from_slice(&sum.to_be_bytes());
            assert!(load(&png).is_err(), "{w} {h}");
        }
        for (w, h) in [(65_535, 65_535), (1, 65_535), (0, 0)] {
            let _ = load(format!("P6 {w} {h} 255\n").as_bytes());
        }
        assert!(gif_frames(&gif((65_535, 65_535), (1, 1), 2)).is_none());
        let odd = gif((1, 1), (65_535, 65_535), 2);
        assert!(gif_frames(&odd).unwrap().next().unwrap().is_err());
        assert!(peak() < had + 700, "{} MB, from {had}", peak());
    }

    #[test]
    fn a_gif_of_very_many_frames_ends() {
        let long = gif((1, 1), (1, 1), 200_000);
        let shown = gif_frames(&long).unwrap().filter(Result::is_ok).count();
        assert_eq!(shown as u64, MAX_FILM / SMALL_FRAME);
        let short = gif((300, 200), (1, 1), 500);
        assert_eq!(gif_frames(&short).unwrap().filter(Result::is_ok).count(), 500);
    }

    #[test]
    fn damaged_pictures_do_no_harm() {
        let had = peak();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut any = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let whole = image::RgbaImage::from_fn(37, 21, |x, y| image::Rgba([(x * 7) as u8, (y * 11) as u8, (x ^ y) as u8, 255]));
        let whole = DynamicImage::ImageRgba8(whole);
        let formats = [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP, ImageFormat::Gif, ImageFormat::Bmp, ImageFormat::Tga, ImageFormat::Pnm];
        let files = formats.map(|f| {
            let mut b = Vec::new();
            let i = if f == ImageFormat::Jpeg { DynamicImage::ImageRgb8(whole.to_rgb8()) } else { whole.clone() };
            i.write_to(&mut Cursor::new(&mut b), f).unwrap();
            assert!(load_as(&b, f).is_ok(), "{f:?}");
            (b, f)
        });
        let mut n = 0;
        while n < 30_000 {
            let (whole, format) = &files[n % files.len()];
            let mut b = whole.clone();
            for _ in 0..1 + any(6) {
                let at = if any(2) == 0 { any(48.min(b.len())) } else { any(b.len()) };
                b[at] = [0, 1, 0x7F, 0x80, 0xFF, any(256) as u8][any(6)];
            }
            if any(4) == 0 {
                b.truncate(any(b.len()));
            }
            let _ = load_as(&b, *format).map(DynamicImage::into_rgba8);
            if *format == ImageFormat::Gif {
                let _ = gif_frames(&b).map(|f| f.take(50).count());
                let _ = crate::texture_light::decode(&b);
            }
            n += 1;
        }
        assert!(peak() < had + 1500, "{} MB after {n}, from {had}", peak());
        println!("{n} files, {} MB", peak());
    }
}
