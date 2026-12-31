//! The console's `screenshot` (`ss`): the next frame is read back from the
//! window, without the console over it, cut to the view of the game (or to
//! the editor's 3D view), and written as a JPEG on a thread of its own. The
//! console then says where it is, with links that open it and its folder.

use crate::gfx::Capture;
use crate::App;
use egui::Rect;
use fio_app::local_time::{local, LocalTime};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::SystemTime;

/// Of 100: fine edges stay clean, at some 1 MB for a full HD picture.
const QUALITY: u8 = 92;

#[derive(Default)]
pub(crate) struct Screenshots {
    /// The command was given: the next frame is to be one.
    pub(crate) asked: bool,
    /// The frame being built is one: the console is left out of it.
    pub(crate) taking: bool,
    /// The part of the window wanted from the frame that is being drawn, in
    /// points, and how many pixels a point is; `None`: all of the window.
    drawn: Option<Option<(Rect, f32)>>,
    written: Vec<Receiver<Result<PathBuf, String>>>,
}

/// A picture's part `[left, top, right, bottom]` (in pixels; as much of it
/// as there is) as RGB, and its size.
fn cut(c: &Capture, part: Option<[f32; 4]>) -> (Vec<u8>, [u32; 2]) {
    let (w, h) = (c.width, c.height);
    let within = |v: f32, most: u32| (v.round().max(0.0) as u32).min(most);
    let [l, t, r, b] = part.map_or([0, 0, w, h], |p| {
        [
            within(p[0], w),
            within(p[1], h),
            within(p[2], w),
            within(p[3], h),
        ]
    });
    // (A view of no size: the window as it is.)
    let [l, t, r, b] = if r > l && b > t {
        [l, t, r, b]
    } else {
        [0, 0, w, h]
    };
    let mut rgb = Vec::with_capacity(((r - l) * (b - t) * 3) as usize);
    for y in t..b {
        let at = |x: u32| ((y * w + x) * 4) as usize;
        for px in c.rgba[at(l)..at(r)].chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
        }
    }
    (rgb, [r - l, b - t])
}

/// `CTF_Hexagon_2026-12-31_02-05-09`: what it shows and when.
fn name(of: &str, t: LocalTime) -> String {
    let plain = |c: char| {
        if c.is_alphanumeric() || c == '-' {
            c
        } else {
            '_'
        }
    };
    let of: String = of.chars().map(plain).take(60).collect();
    let of = if of.is_empty() { "Fio" } else { &of };
    format!(
        "{of}_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// Write it into `dir`, over nothing that is there. Where it is, in full.
fn write(dir: &Path, name: &str, rgb: &[u8], [w, h]: [u32; 2]) -> Result<PathBuf, String> {
    let wrong = |e: &dyn std::fmt::Display| format!("{}: {e}", dir.display());
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .encode(rgb, w, h, image::ExtendedColorType::Rgb8)
        .map_err(|e| wrong(&e))?;
    std::fs::create_dir_all(dir).map_err(|e| wrong(&e))?;
    let dir = std::path::absolute(dir).map_err(|e| wrong(&e))?;
    for n in 1.. {
        let more = if n == 1 {
            String::new()
        } else {
            format!("_{n}")
        };
        let path = dir.join(format!("{name}{more}.jpg"));
        let new = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match new {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(&jpeg).map_err(|e| wrong(&e))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(wrong(&e)),
        }
    }
    unreachable!("a free name comes")
}

impl App {
    pub(crate) fn cmd_screenshot(&mut self) {
        self.shots.asked = true;
        self.request_redraw();
        self.egui_ctx.request_repaint();
    }

    /// Before a frame is built: whether it is to be one, and what earlier
    /// ones came to.
    pub(crate) fn screenshots_step(&mut self) {
        self.shots.taking = std::mem::take(&mut self.shots.asked);
        let mut done = Vec::new();
        self.shots.written.retain(|r| match r.try_recv() {
            Ok(answer) => {
                done.push(answer);
                false
            }
            Err(e) => e == std::sync::mpsc::TryRecvError::Empty,
        });
        for answer in done {
            match answer {
                Ok(path) => self.ui.console.file("Info", "Screenshot saved:", path),
                Err(e) => self.log("Error", format!("screenshot: could not be written: {e}")),
            }
        }
    }

    /// The frame goes to be drawn: whether it is to be read back.
    pub(crate) fn screenshot_sent(&mut self, ppp: f32) -> bool {
        if !std::mem::take(&mut self.shots.taking) {
            return false;
        }
        use fio_app::docks::DockId;
        let here = self.ui.scene_visible && !self.ui.docks.is_outside(DockId::View3D);
        let part = self.ui.view3d.filter(|_| here).map(|view| {
            // (While editing, without the tools along its top.)
            let strip = if self.playing() {
                None
            } else {
                self.strip_rect(view)
            };
            let top = strip.map_or(view.top(), |s| s.bottom());
            (
                Rect::from_min_max(egui::pos2(view.left(), top), view.max),
                ppp,
            )
        });
        self.shots.drawn = Some(part);
        // The next frame takes it back.
        self.request_redraw();
        self.egui_ctx.request_repaint();
        true
    }

    /// A frame is drawn, with what was read back of it.
    pub(crate) fn screenshot_drawn(&mut self, frame: Option<&Capture>) {
        let Some(part) = self.shots.drawn.take() else {
            return;
        };
        let Some(frame) = frame else {
            // (The window could not be drawn on, being resized or covered.)
            self.shots.asked = true;
            return;
        };
        let part = part.map(|(r, k)| [r.left(), r.top(), r.right(), r.bottom()].map(|v| v * k));
        let (rgb, size) = cut(frame, part);
        let dir = fio_app::user_paths::screenshots_dir(&self.root);
        let of = self.ed.path.as_deref().and_then(Path::file_stem);
        let of = match of {
            Some(stem) => stem.to_string_lossy().into_owned(),
            None => self.world_name(),
        };
        let of = of
            .trim_end_matches(" with kit")
            .trim_end_matches(".json")
            .to_string();
        let name = name(&of, local(SystemTime::now()));
        let (tell, told) = channel();
        self.shots.written.push(told);
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let _ = tell.send(write(&dir, &name, &rgb, size));
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Capture {
        let px = |n: u32| [(n % 4 * 60) as u8, (n / 4 * 60) as u8, 200, 255];
        Capture {
            width: 4,
            height: 3,
            rgba: (0..12).flat_map(px).collect(),
        }
    }

    #[test]
    fn a_part_is_cut_out_of_the_window() {
        let (rgb, size) = cut(&picture(), Some([1.0, 1.0, 3.0, 9.0]));
        assert_eq!(size, [2, 2]);
        assert_eq!(
            rgb,
            [60, 60, 200, 120, 60, 200, 60, 120, 200, 120, 120, 200]
        );
        assert_eq!(cut(&picture(), None).1, [4, 3]);
        assert_eq!(
            cut(&picture(), Some([2.0, 2.0, 2.0, 2.0])).1,
            [4, 3],
            "a view of no size"
        );
    }

    #[test]
    fn each_is_a_jpeg_of_its_own() {
        let dir = std::env::temp_dir().join(format!("fio shots {}", std::process::id()));
        let t = LocalTime {
            year: 2026,
            month: 12,
            day: 31,
            hour: 2,
            minute: 5,
            second: 9,
        };
        let name = name("a map/../x", t);
        assert_eq!(name, "a_map____x_2026-12-31_02-05-09");
        let (rgb, size) = cut(&picture(), None);
        let all = [(); 2].map(|()| write(&dir, &name, &rgb, size).unwrap());
        assert_eq!(all[0], dir.join(format!("{name}.jpg")));
        assert_eq!(all[1], dir.join(format!("{name}_2.jpg")));
        let read = image::open(&all[0]).unwrap().to_rgb8();
        assert_eq!(read.dimensions(), (4, 3));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
