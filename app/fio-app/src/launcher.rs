//! The launcher (Rust only; owner, 2027-01-01): Fio started by itself asks
//! what for, every time. The splash's picture with "Start Editor" under it,
//! and "More options", which makes the window taller for "Start Multiplayer".
//! Drawn on the CPU, as the splash is: nothing is loaded yet, so a game does
//! not wait for the editor. A file opened with Fio is never asked about.

use crate::splash::{mix, width, Picture, Surface};
use ab_glyph::{Font, ScaleFont};
use fio_app::platform::{asked, Asked};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::window::{CursorIcon, Window, WindowId};

/// What was chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Multiplayer,
    Editor,
    /// A file opened from Finder while it asked.
    File(PathBuf),
    /// Closed: Fio ends.
    Nothing,
}

/// What there is under the picture, from the top.
const EDITOR: usize = 0;
const MORE: usize = 1;
const GAME: usize = 2;
/// Round all of it, a button and "More options", in the picture's own pixels.
const EDGE: f32 = 20.0;
const TALL: f32 = 46.0;
const MORE_TALL: f32 = 46.0;
/// The cross that closes it: how far in, and its side.
const CROSS: f32 = 30.0;
const GROUND: [u8; 3] = [0x1b, 0x21, 0x30];

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Button(usize),
    Cross,
    Picture,
}

/// Low corner and high corner.
type Area = [f32; 4];

/// What is under a picture of `size`, with the options `open` or not.
fn rows(size: [u32; 2], open: bool) -> Vec<Area> {
    let [w, h] = size.map(|v| v as f32);
    let more = h + EDGE + TALL;
    let game = more + MORE_TALL + EDGE / 2.0;
    let mut all = vec![
        [EDGE, h + EDGE, w - EDGE, more],
        [EDGE, more, w - EDGE, more + MORE_TALL],
    ];
    all.extend(open.then_some([EDGE, game, w - EDGE, game + TALL]));
    all
}

/// The window, in the picture's own pixels.
fn whole(size: [u32; 2], open: bool) -> [u32; 2] {
    let rows = rows(size, open);
    let low = rows.last().map_or(0.0, |r| r[3]);
    [size[0], (low + if open { EDGE } else { 0.0 }) as u32]
}

fn under(size: [u32; 2], open: bool, [x, y]: [f32; 2]) -> Option<Part> {
    let [w, h] = size.map(|v| v as f32);
    let hit = |b: &Area| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y);
    if let Some(i) = rows(size, open).iter().position(hit) {
        return Some(Part::Button(i));
    }
    if y >= h {
        return None;
    }
    Some(if y < CROSS && x >= w - CROSS {
        Part::Cross
    } else {
        Part::Picture
    })
}

struct Launcher {
    picture: Picture,
    shown: Option<(Rc<Window>, Surface)>,
    /// The one Enter presses: the last one touched.
    at: usize,
    /// "More options" was pressed.
    open: bool,
    over: Option<Part>,
    pointer: [f32; 2],
    choice: Option<Choice>,
}

/// Ask. None where there can be no window: then the editor opens, as it did.
pub fn ask(el: &mut EventLoop<()>, root: &std::path::Path) -> Option<Choice> {
    let mut l = Launcher {
        picture: Picture::load(root)?,
        shown: None,
        at: EDITOR,
        open: false,
        over: None,
        pointer: [-1.0; 2],
        choice: None,
    };
    el.run_app_on_demand(&mut l).ok()?;
    l.choice
}

impl Launcher {
    fn open(&mut self, el: &ActiveEventLoop) -> Option<()> {
        let [w, h] = whole(self.picture.size, self.open);
        let attrs = Window::default_attributes()
            .with_title("Fio")
            .with_decorations(false)
            .with_resizable(false);
        let attrs = crate::splash::centred(el, attrs, LogicalSize::new(w, h));
        let window = Rc::new(el.create_window(attrs).ok()?);
        let context = softbuffer::Context::new(window.clone()).ok()?;
        let surface = Surface::new(&context, window.clone()).ok()?;
        window.focus_window();
        window.request_redraw();
        self.shown = Some((window, surface));
        Some(())
    }

    fn choose(&mut self, el: &ActiveEventLoop, what: Choice) {
        self.choice.get_or_insert(what);
        el.exit();
    }

    fn press(&mut self, el: &ActiveEventLoop, i: usize) {
        match i {
            EDITOR => self.choose(el, Choice::Editor),
            GAME => self.choose(el, Choice::Multiplayer),
            _ => {
                self.open = !self.open;
                let [w, h] = whole(self.picture.size, self.open);
                if let Some((window, _)) = &self.shown {
                    let _ = window.request_inner_size(LogicalSize::new(w, h));
                    window.request_redraw();
                }
            }
        }
    }

    /// What the system asked meanwhile (a Mac: Finder's file, Quit).
    fn answer(&mut self, el: &ActiveEventLoop) {
        for what in asked() {
            self.choose(
                el,
                match what {
                    Asked::Open(path) => Choice::File(path),
                    Asked::Quit => Choice::Nothing,
                },
            );
        }
    }

    fn redraw(&mut self) {
        let Some((window, surface)) = &mut self.shown else {
            return;
        };
        let size = window.inner_size();
        let (Ok(w), Ok(h)) = (size.width.try_into(), size.height.try_into()) else {
            return;
        };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut out) = surface.buffer_mut() else {
            return;
        };
        let size = [size.width, size.height];
        draw(&self.picture, &mut out, size, self.open, self.at, self.over);
        let _ = out.present();
    }
}

impl ApplicationHandler for Launcher {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        // (A file double-clicked on a Mac is told of before this.)
        self.answer(el);
        if self.choice.is_none() && self.shown.is_none() && self.open(el).is_none() {
            el.exit();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        let Some((window, _)) = &self.shown else {
            return;
        };
        let window = window.clone();
        let was = (self.at, self.over);
        match ev {
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::CloseRequested => self.choose(el, Choice::Nothing),
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_) => {
                window.request_redraw()
            }
            WindowEvent::CursorMoved { position, .. } => {
                let k = self.picture.size[0] as f32 / window.inner_size().width.max(1) as f32;
                self.pointer = [position.x as f32 * k, position.y as f32 * k];
                self.over = under(self.picture.size, self.open, self.pointer);
                if let Some(Part::Button(i)) = self.over {
                    self.at = i;
                }
                window.set_cursor(match self.over {
                    Some(Part::Button(_) | Part::Cross) => CursorIcon::Pointer,
                    _ => CursorIcon::Default,
                });
            }
            WindowEvent::CursorLeft { .. } => self.over = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                // (It has no title bar to move it by.)
                if self.over == Some(Part::Picture) {
                    let _ = window.drag_window();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => match self.over {
                Some(Part::Button(i)) => self.press(el, i),
                Some(Part::Cross) => self.choose(el, Choice::Nothing),
                _ => {}
            },
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                match event.logical_key {
                    Key::Named(NamedKey::Escape) => self.choose(el, Choice::Nothing),
                    Key::Named(NamedKey::Enter | NamedKey::Space) if !event.repeat => {
                        self.press(el, self.at)
                    }
                    Key::Named(key @ (NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::Tab)) => {
                        let n = rows(self.picture.size, self.open).len();
                        let by = if key == NamedKey::ArrowUp { n - 1 } else { 1 };
                        self.at = (self.at + by) % n;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if was != (self.at, self.over) {
            window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.answer(el);
        el.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + Duration::from_millis(200),
        ));
    }
}

fn unpack(p: u32) -> [u8; 3] {
    let [_, r, g, b] = p.to_be_bytes();
    [r, g, b]
}

fn pack(c: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, c[0], c[1], c[2]])
}

/// How much of a pixel at (`x`, `y`) a box with round corners covers, and how
/// far inside its edge that is.
fn cover(b: &Area, round: f32, x: f32, y: f32) -> (f32, f32) {
    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let dx = (x - cx).abs() - (b[2] - b[0]) / 2.0 + round;
    let dy = (y - cy).abs() - (b[3] - b[1]) / 2.0 + round;
    let out = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round;
    ((0.5 - out).clamp(0.0, 1.0), -out)
}

/// All of it, into `out` (0RGB) of `size` pixels.
fn draw(p: &Picture, out: &mut [u32], size: [u32; 2], open: bool, at: usize, over: Option<Part>) {
    let k = size[0] as f32 / p.size[0] as f32;
    let tall = ((p.size[1] as f32 * k).round() as u32).min(size[1]);
    for (i, px) in out.iter_mut().enumerate() {
        let (x, y) = (i as u32 % size[0], i as u32 / size[0]);
        *px = pack(match y < tall {
            true => p.smooth((x as f32 + 0.5) / k, (y as f32 + 0.5) / k, GROUND),
            false => GROUND,
        });
    }
    for (i, b) in rows(p.size, open).iter().enumerate() {
        let b = b.map(|v| v * k);
        let (chosen, lit) = (i == at, over == Some(Part::Button(i)));
        let middle = (b[1] + b[3]) / 2.0;
        if i == MORE {
            let ink = match chosen || lit {
                true => [0xff, 0xff, 0xff],
                false => [0xb9, 0xc1, 0xcf],
            };
            arrow(out, size, [b[0] + 8.0 * k, middle], k, open);
            let label = ["More options", "Fewer options"][usize::from(open)];
            let from = [b[0] + 24.0 * k, middle];
            write(p, out, size, label, from, 18.0 * k, ink);
            if open {
                let y = b[3] as u32;
                for x in b[0] as u32..b[2] as u32 {
                    out[(y * size[0] + x) as usize] = pack([0x30, 0x36, 0x44]);
                }
            }
            continue;
        }
        let (top, low) = match i {
            EDITOR if lit => ([0xff, 0xb0, 0x45], [0xf5, 0x87, 0x0c]),
            EDITOR => ([0xff, 0x9d, 0x1f], [0xe8, 0x75, 0x00]),
            _ if lit => ([0x3b, 0x47, 0x5e], [0x3b, 0x47, 0x5e]),
            _ => ([0x2b, 0x34, 0x46], [0x2b, 0x34, 0x46]),
        };
        // (Where Enter goes.)
        let (rim, thick) = match chosen {
            true => ([0xff, 0xd9, 0xa0], 2.0 * k),
            false => ([0x41, 0x4a, 0x5b], k),
        };
        for y in b[1] as u32..(b[3].ceil() as u32).min(size[1]) {
            for x in b[0] as u32..(b[2].ceil() as u32).min(size[0]) {
                let (much, inside) = cover(&b, 7.0 * k, x as f32 + 0.5, y as f32 + 0.5);
                let fill = mix(top, low, (y as f32 - b[1]) / (b[3] - b[1]));
                let ink = mix(rim, fill, (inside - thick + 0.5).clamp(0.0, 1.0));
                let px = &mut out[(y * size[0] + x) as usize];
                *px = pack(mix(unpack(*px), ink, much));
            }
        }
        let (label, ink) = match i {
            EDITOR => ("Start Editor", [0x1d, 0x0f, 0x00]),
            _ => ("Start Multiplayer", [0xee, 0xf0, 0xf3]),
        };
        write(
            p,
            out,
            size,
            label,
            [b[0] + 16.0 * k, middle],
            21.0 * k,
            ink,
        );
    }
    // The cross.
    let mid = [(p.size[0] as f32 - CROSS / 2.0) * k, CROSS / 2.0 * k];
    let (arm, ink) = match over == Some(Part::Cross) {
        true => (5.5 * k, [0xff, 0xff, 0xff]),
        false => (4.5 * k, [0xe8, 0xdd, 0xcc]),
    };
    for y in 0..((CROSS * k) as u32).min(size[1]) {
        for x in size[0].saturating_sub((CROSS * k) as u32)..size[0] {
            let (dx, dy) = (x as f32 + 0.5 - mid[0], y as f32 + 0.5 - mid[1]);
            let line = (dx.abs() - dy.abs()).abs() * std::f32::consts::FRAC_1_SQRT_2;
            let much = (0.9 * k - line + 0.5).clamp(0.0, 1.0)
                * (arm - dx.abs().max(dy.abs()) + 0.5).clamp(0.0, 1.0);
            let px = &mut out[(y * size[0] + x) as usize];
            *px = pack(mix(unpack(*px), ink, much));
        }
    }
}

/// The mark before "More options": down, or up where they are open.
fn arrow(out: &mut [u32], size: [u32; 2], mid: [f32; 2], k: f32, up: bool) {
    let r = (8.0 * k) as i32;
    for (dx, dy) in (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y))) {
        let (x, y) = (mid[0] as i32 + dx, mid[1] as i32 + dy);
        let (dx, dy) = (dx as f32, if up { -dy } else { dy } as f32);
        let line = (dy + dx.abs() - 2.5 * k).abs() * std::f32::consts::FRAC_1_SQRT_2;
        let much = (k - line + 0.5).clamp(0.0, 1.0) * (5.0 * k - dx.abs() + 0.5).clamp(0.0, 1.0);
        if x >= 0 && y >= 0 && x < size[0] as i32 && y < size[1] as i32 {
            let px = &mut out[(y as u32 * size[0] + x as u32) as usize];
            *px = pack(mix(unpack(*px), [0xff, 0x9d, 0x1f], much));
        }
    }
}

/// `text` from `from` on, its middle at that height.
fn write(
    p: &Picture,
    out: &mut [u32],
    size: [u32; 2],
    text: &str,
    from: [f32; 2],
    tall: f32,
    ink: [u8; 3],
) {
    let Some(font) = p.bold.as_ref().or(p.font.as_ref()) else {
        return;
    };
    let font = font.as_scaled(tall);
    debug_assert!(width(&font, text) < size[0] as f32);
    let (mut x, base) = (from[0], from[1] + (font.ascent() + font.descent()) / 2.0);
    for c in text.chars() {
        let id = font.glyph_id(c);
        let glyph = id.with_scale_and_position(font.scale(), ab_glyph::point(x, base));
        x += font.h_advance(id);
        let Some(shape) = font.outline_glyph(glyph) else {
            continue;
        };
        let at = shape.px_bounds().min;
        shape.draw(|gx, gy, much| {
            let (x, y) = (at.x as i64 + i64::from(gx), at.y as i64 + i64::from(gy));
            if (0..i64::from(size[0])).contains(&x) && (0..i64::from(size[1])).contains(&y) {
                let px = &mut out[(y * i64::from(size[0]) + x) as usize];
                *px = pack(mix(unpack(*px), ink, much.min(1.0)));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_is_where_it_is_drawn() {
        let root = fio_sim::assets::default_project_root();
        let p = Picture::load(&root).expect("the splash's picture");
        let pixels = |k: u32, open, over| {
            let size = whole(p.size, open).map(|v| v * k);
            let mut out = vec![0; (size[0] * size[1]) as usize];
            draw(&p, &mut out, size, open, EDITOR, over);
            (size, out)
        };
        for (k, open) in [(1, false), (1, true), (2, false), (2, true)] {
            let (size, out) = pixels(k, open, None);
            if let Some(to) = std::env::var_os("FIO_LAUNCHER_SHOT") {
                let rgb = out.iter().flat_map(|p| unpack(*p)).collect();
                let shot = image::RgbImage::from_raw(size[0], size[1], rgb).unwrap();
                shot.save(format!("{}{k}{open}.png", to.to_string_lossy()))
                    .unwrap();
            }
            let all = rows(p.size, open);
            assert_eq!(all.len(), if open { 3 } else { 2 });
            for (i, b) in all.iter().enumerate() {
                let mid = [(b[0] + b[2]) / 2.0 + 100.0, (b[1] + b[3]) / 2.0];
                assert_eq!(under(p.size, open, mid), Some(Part::Button(i)));
                let [x, y] = mid.map(|v| v as u32 * k);
                let c = unpack(out[(y * size[0] + x) as usize]);
                assert_eq!(c[0] > 0xe0, i == EDITOR, "{c:?}");
                // (Lit under the pointer.)
                assert_ne!(pixels(k, open, Some(Part::Button(i))).1, out);
            }
        }
        // (What is not shown is not pressed.)
        let b = rows(p.size, true)[GAME];
        assert_eq!(under(p.size, false, [b[0] + 9.0, b[1] + 9.0]), None);
        let w = p.size[0] as f32;
        assert_eq!(under(p.size, true, [w - 5.0, 5.0]), Some(Part::Cross));
        assert_eq!(under(p.size, true, [50.0, 50.0]), Some(Part::Picture));
        let edge = [3.0, p.size[1] as f32 + 30.0];
        assert_eq!(under(p.size, true, edge), None);
    }
}
