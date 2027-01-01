//! The start-up splash (`ProgressSplashScreen` in `main.py`): the picture, a
//! thin bar and the stage under way, in a frameless window in the middle of
//! the screen while the map is read and the renderer made ready. Drawn on
//! the CPU: there is no GPU device yet. Whatever fails, Fio starts without.

use ab_glyph::{Font, FontVec, ScaleFont};
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

/// The bar (`BAR_HEIGHT` is 10; thinner by the owner), and the line of text beneath the bar.
const BAR: u32 = 4;
const TEXT: u32 = 22;

/// Between two drawings of one stage: a count that runs is read well enough
/// so, and the thread that draws it has the loading to do.
const BEAT: Duration = Duration::from_millis(66);

pub(crate) struct Picture {
    pub(crate) size: [u32; 2],
    rgba: Vec<u8>,
    pub(crate) font: Option<FontVec>,
    /// The launcher's buttons' (`launcher.rs`).
    pub(crate) bold: Option<FontVec>,
    /// The picture's own rows as the window shows them, at the size they were
    /// made for: made once, for only the bar and its text ever change.
    shown: ([u32; 2], Vec<u32>),
}

pub(crate) type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

pub struct Splash {
    window: Rc<Window>,
    surface: Surface,
    picture: Picture,
    times: Option<Times>,
    /// The furthest the bar has been, and what was drawn last and when.
    percent: u32,
    drawn: Option<(String, Instant)>,
}

/// With `FIO_LOAD_TIMES` set: how long each stage took, printed as the next
/// one begins, with the processor time of all threads (Linux). A stage is
/// its text up to the first digit.
struct Times {
    stage: String,
    began: (Instant, f64),
    start: (Instant, f64),
}

impl Times {
    fn new() -> Option<Times> {
        std::env::var_os("FIO_LOAD_TIMES")?;
        let now = Self::now();
        Some(Times {
            stage: "Opening the splash".into(),
            began: now,
            start: now,
        })
    }

    fn now() -> (Instant, f64) {
        // (`utime`, `stime`: the 14th and 15th, in hundredths; the name may hold spaces.)
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
        let ticks = stat
            .rsplit(')')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .skip(11)
            .take(2);
        (
            Instant::now(),
            ticks.filter_map(|t| t.parse::<f64>().ok()).sum::<f64>() / 100.0,
        )
    }

    fn line(what: &str, a: (Instant, f64), b: (Instant, f64)) {
        eprintln!(
            "load: {:7.3} s, {:6.2} s of processor: {what}",
            (b.0 - a.0).as_secs_f64(),
            b.1 - a.1
        );
    }

    fn next(&mut self, stage: &str) {
        let stage = stage_of(stage);
        if stage != self.stage {
            let now = Self::now();
            Self::line(&self.stage, self.began, now);
            (self.stage, self.began) = (stage.to_string(), now);
        }
    }
}

impl Drop for Times {
    fn drop(&mut self) {
        self.next("");
        Self::line("all of it, to the first picture", self.start, Self::now());
    }
}

/// With `FIO_LOAD_TIMES` set: how long after the first picture the last of
/// what was left for later had come.
pub fn all_here(since: Instant) {
    if std::env::var_os("FIO_LOAD_TIMES").is_some() {
        let took = since.elapsed().as_secs_f64();
        eprintln!("load: {took:7.3} s: the rest, after the first picture");
    }
}

/// A stage without its counts.
fn stage_of(text: &str) -> &str {
    let end = text.find(|c: char| c.is_ascii_digit());
    text[..end.unwrap_or(text.len())].trim_end()
}

/// A window of `size` in the middle of the screen.
pub(crate) fn centred(
    el: &ActiveEventLoop,
    attrs: WindowAttributes,
    size: LogicalSize<u32>,
) -> WindowAttributes {
    let attrs = attrs.with_inner_size(size);
    let screen = el
        .primary_monitor()
        .or_else(|| el.available_monitors().next());
    let Some(m) = screen else { return attrs };
    let size = size.to_physical::<i32>(m.scale_factor());
    let (at, all) = (m.position(), m.size());
    let mid = |at: i32, all: u32, size: i32| at + (all as i32 - size) / 2;
    attrs.with_position(PhysicalPosition::new(
        mid(at.x, all.width, size.width),
        mid(at.y, all.height, size.height),
    ))
}

/// Opens the window, and is done once it has been drawn.
struct Opening {
    picture: Option<Picture>,
    splash: Option<Splash>,
    until: Instant,
}

impl Opening {
    fn open(&mut self, el: &ActiveEventLoop) -> Option<Splash> {
        let picture = self.picture.take()?;
        let size = LogicalSize::new(picture.size[0], picture.size[1] + BAR + TEXT);
        let attrs = Window::default_attributes()
            .with_title("Fio")
            .with_decorations(false)
            .with_resizable(false)
            .with_window_level(WindowLevel::AlwaysOnTop);
        let attrs = centred(el, attrs, size);
        let window = Rc::new(el.create_window(attrs).ok()?);
        let context = softbuffer::Context::new(window.clone()).ok()?;
        let surface = Surface::new(&context, window.clone()).ok()?;
        window.request_redraw();
        Some(Splash {
            window,
            surface,
            picture,
            times: Times::new(),
            percent: 0,
            drawn: None,
        })
    }
}

impl ApplicationHandler for Opening {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.splash = self.open(el);
        if self.splash.is_none() {
            el.exit();
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.until));
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        if let (WindowEvent::RedrawRequested, Some(s)) = (ev, &mut self.splash) {
            s.progress(5, "Starting");
            el.exit();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if Instant::now() >= self.until {
            el.exit();
        }
    }
}

impl Splash {
    /// Show it, before `el` runs the app. A window system that does not ask
    /// for its picture soon is not waited for.
    pub fn open(el: &mut EventLoop<()>, root: &std::path::Path) -> Option<Splash> {
        let until = Instant::now() + Duration::from_millis(250);
        let mut opening = Opening {
            picture: Some(Picture::load(root)?),
            splash: None,
            until,
        };
        el.run_app_on_demand(&mut opening).ok()?;
        opening.splash
    }

    /// Another, while the app runs.
    pub fn in_loop(el: &ActiveEventLoop, root: &std::path::Path) -> Option<Splash> {
        let mut opening = Opening {
            picture: Some(Picture::load(root)?),
            splash: None,
            until: Instant::now(),
        };
        opening.open(el)
    }

    /// `set_progress(value, message)`: a new stage is drawn at once, a count
    /// within one every [`BEAT`]. The bar never goes back.
    pub fn progress(&mut self, percent: u32, stage: &str) {
        if let Some(t) = &mut self.times {
            t.next(stage);
        }
        self.percent = self.percent.max(percent);
        let percent = self.percent;
        let soon = |(last, at): &(String, Instant)| {
            stage_of(last) == stage_of(stage) && at.elapsed() < BEAT
        };
        if self.drawn.as_ref().is_some_and(soon) {
            return;
        }
        self.drawn = Some((stage.to_string(), Instant::now()));
        let text = format!("{percent}%  {stage}");
        self.present(|p, out, size| p.draw(out, size, percent, &text));
    }

    /// `text` in the picture's place, as many lines as it takes.
    pub fn say(&mut self, text: &str) {
        self.present(|p, out, size| p.words(out, size, text));
    }

    fn present(&mut self, draw: impl FnOnce(&mut Picture, &mut [u32], [u32; 2])) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (size.width.try_into().ok(), size.height.try_into().ok()) else {
            return;
        };
        if self.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut out) = self.surface.buffer_mut() else {
            return;
        };
        draw(&mut self.picture, &mut out, [size.width, size.height]);
        let _ = out.present();
    }
}

const GROUND: [u8; 3] = [0x2b; 3];

fn pack(c: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, c[0], c[1], c[2]])
}

pub(crate) fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [0, 1, 2].map(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

type Scaled<'a> = ab_glyph::PxScaleFont<&'a FontVec>;

pub(crate) fn width(font: &Scaled<'_>, text: &str) -> f32 {
    text.chars()
        .map(|c| font.h_advance(font.glyph_id(c)))
        .sum::<f32>()
}

/// `text` in the middle of its line, on `base`.
fn write(out: &mut [u32], size: [u32; 2], font: &Scaled<'_>, text: &str, base: f32) {
    let mut x = (size[0] as f32 - width(font, text)) / 2.0;
    for c in text.chars() {
        let id = font.glyph_id(c);
        let glyph = id.with_scale_and_position(font.scale(), ab_glyph::point(x, base));
        x += font.h_advance(id);
        let Some(shape) = font.outline_glyph(glyph) else {
            continue;
        };
        let at = shape.px_bounds().min;
        shape.draw(|gx, gy, cover| {
            let (px, py) = (at.x as i64 + i64::from(gx), at.y as i64 + i64::from(gy));
            if (0..i64::from(size[0])).contains(&px) && (0..i64::from(size[1])).contains(&py) {
                let ink = mix(GROUND, [0xe0; 3], cover.min(1.0));
                out[(py * i64::from(size[0]) + px) as usize] = pack(ink);
            }
        });
    }
}

impl Picture {
    pub(crate) fn load(root: &std::path::Path) -> Option<Picture> {
        let mut assets = fio_sim::assets::Assets::new(root);
        let image = fio_sim::pictures::load(&assets.bytes("assets/splash.png")?)
            .ok()?
            .to_rgba8();
        let font = assets.bytes("assets/fonts/editor/FioUI-Regular.ttf");
        let bold = assets.bytes("assets/fonts/editor/FioUI-Semibold.ttf");
        Some(Picture {
            bold: bold.and_then(|b| FontVec::try_from_vec(b).ok()),
            size: [image.width(), image.height()],
            rgba: image.into_raw(),
            font: font.and_then(|b| FontVec::try_from_vec(b).ok()),
            shown: Default::default(),
        })
    }

    /// Its colour at a place (its own pixels), between the nearest four, on
    /// `ground`.
    pub(crate) fn smooth(&self, x: f32, y: f32, ground: [u8; 3]) -> [u8; 3] {
        let (x, y) = ((x - 0.5).max(0.0), (y - 0.5).max(0.0));
        let at = |x: u32, y: u32| {
            let (x, y) = (x.min(self.size[0] - 1), y.min(self.size[1] - 1));
            let j = 4 * (y * self.size[0] + x) as usize;
            let c = &self.rgba[j..j + 4];
            mix(ground, [c[0], c[1], c[2]], f32::from(c[3]) / 255.0)
        };
        let (i, j) = (x as u32, y as u32);
        let row = |j: u32| mix(at(i, j), at(i + 1, j), x.fract());
        mix(row(j), row(j + 1), y.fract())
    }

    /// `text` alone, its lines broken between words to fit.
    fn words(&self, out: &mut [u32], size: [u32; 2], text: &str) {
        out.fill(pack(GROUND));
        let Some(font) = &self.font else { return };
        let font = font.as_scaled(14.6 * size[0] as f32 / self.size[0] as f32);
        let mut lines: Vec<String> = Vec::new();
        for part in text.lines() {
            lines.push(String::new());
            for word in part.split_whitespace() {
                let line = lines.last_mut().expect("a line");
                let longer = format!("{line} {word}");
                if line.is_empty() || width(&font, &longer) <= size[0] as f32 * 0.9 {
                    *line = longer.trim_start().to_owned();
                } else {
                    lines.push(word.to_owned());
                }
            }
        }
        let tall = font.height() * 1.4;
        let top = (size[1] as f32 - tall * lines.len() as f32) / 2.0;
        for (i, line) in lines.iter().enumerate() {
            write(
                out,
                size,
                &font,
                line,
                top + tall * i as f32 + font.ascent(),
            );
        }
    }

    /// Everything, into `out` (0RGB) of `size` pixels.
    fn draw(&mut self, out: &mut [u32], size: [u32; 2], percent: u32, text: &str) {
        let k = size[0] as f32 / self.size[0] as f32;
        let ground = GROUND;
        let tall = (self.size[1] as f32 * k) as u32;
        let bar = tall + (BAR as f32 * k) as u32;
        let done = size[0] * percent.min(100) / 100;
        let above = (tall.min(size[1]) * size[0]) as usize;
        if self.shown.0 != size {
            let pixel = |i: usize| {
                let (x, y) = (i as u32 % size[0], i as u32 / size[0]);
                let at = |v: u32, n: u32| ((v as f32 / k) as u32).min(n - 1);
                let j = 4 * (at(y, self.size[1]) * self.size[0] + at(x, self.size[0])) as usize;
                let c = &self.rgba[j..j + 4];
                pack(mix(ground, [c[0], c[1], c[2]], f32::from(c[3]) / 255.0))
            };
            self.shown = (size, (0..above).map(pixel).collect());
        }
        out[..above].copy_from_slice(&self.shown.1);
        for (i, px) in out.iter_mut().enumerate().skip(above) {
            let (x, y) = (i as u32 % size[0], i as u32 / size[0]);
            *px = pack(if y < bar && x < done {
                [0xf0, 0x80, 0x00]
            } else if y < bar {
                [0x3c, 0x3f, 0x41]
            } else {
                ground
            });
        }
        let Some(font) = &self.font else { return };
        let font = font.as_scaled(14.6 * k);
        // A long name loses its end, not the line's both.
        let mut text = std::borrow::Cow::from(text);
        while width(&font, &text) > size[0] as f32 - 16.0 * k && text.chars().count() > 8 {
            let keep = text.chars().count() - 2;
            text = text
                .chars()
                .take(keep)
                .chain(['…'])
                .collect::<String>()
                .into();
        }
        let base = (bar + size[1]) as f32 / 2.0 + (font.ascent() + font.descent()) / 2.0;
        write(out, size, &font, &text, base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_is_no_new_stage() {
        assert_eq!(
            stage_of("Loading pictures 3 of 7: a.png"),
            "Loading pictures"
        );
        assert_eq!(stage_of("Loading models 3 of 7"), "Loading models");
        assert_eq!(stage_of("Starting the renderer"), "Starting the renderer");
    }

    #[test]
    fn the_bar_fills_under_the_picture() {
        let mut p = Picture {
            size: [100, 20],
            rgba: vec![255; 100 * 20 * 4],
            font: None,
            bold: None,
            shown: Default::default(),
        };
        let size = [200, 92];
        let mut out = vec![0; 200 * 92];
        p.draw(&mut out, [100, 92], 25, "");
        // (Another size, then twice the same: the picture is kept.)
        p.draw(&mut out, size, 75, "");
        p.draw(&mut out, size, 25, "");
        let at = |x: usize, y: usize| out[y * 200 + x];
        assert_eq!(
            (at(5, 5), at(49, 45), at(50, 45), at(5, 80)),
            (0xffffff, 0xf08000, 0x3c3f41, 0x2b2b2b)
        );
    }

    /// A long message is broken into lines, all of it inside the window.
    #[test]
    fn a_message_is_written_in_lines() {
        let root = fio_sim::assets::default_project_root();
        let Some(p) = Picture::load(&root) else {
            return;
        };
        let size = [400, 240];
        let mut out = vec![0; 400 * 240];
        p.words(
            &mut out,
            size,
            &"The graphics card is too small for Fio. ".repeat(5),
        );
        let ink = |y: usize| {
            out[y * 400..(y + 1) * 400]
                .iter()
                .any(|&c| c != pack(GROUND))
        };
        let rows: Vec<bool> = (0..240).map(ink).collect();
        let lines = rows.windows(2).filter(|w| !w[0] && w[1]).count();
        assert!(lines >= 3, "{lines}");
        assert!(!rows[0] && !rows[239]);
        assert!((0..240).all(|y| out[y * 400] == pack(GROUND)));
    }
}
