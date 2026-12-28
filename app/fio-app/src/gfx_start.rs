//! The renderer made while the map is read: a thread opens the graphics card
//! and makes all that needs no window ([`Gfx::make`]), and has the pipelines
//! of the first picture made (with full lighting to come, its
//! too: advanced.rs). When the window is there, [`Start::finish`]
//! hands over its surface and takes the renderer.
//!
//! The window and its surface are the main thread's (macOS insists). So the
//! adapter is chosen before there is a surface to ask about: the same one as
//! with it, if it can draw there, as wgpu takes the first that can. One that
//! cannot (a second graphics card has the screen), or a thread that failed,
//! and the renderer is made as it always was, by [`Gfx::new`].

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;
use winit::window::Window;

use fio_app::graphics::Graphics;
use fio_app::quality::Lighting;

use crate::gfx::{Card, Gfx};
use crate::later::load_time;

/// What nearly every map's first picture draws with in Classic, by the name
/// of the fragment shader. Others the map needs come from [`for_map`], and
/// whatever none of these names is made when it is drawn with: a name missing
/// here costs time, nothing else. (Advanced's are all made before it draws:
/// advanced.rs.)
const FIRST: [&str; 10] = [
    "grid_fs",
    "colour_fs",
    "mark_fs",
    "fs",
    "model_fs",
    "volume_fs",
    "sprite_fs",
    "clip_fs",
    "aid_grid_fs",
    "aid_fs",
];
/// The ground's (passes/terrain.rs): by far the slowest to make.
pub const TERRAIN: [&str; 3] = ["ground_fs", "skirt_fs", "grass_fs"];
/// The clouds' (passes/sky.rs), over a panorama or the plain background.
const CLOUDS: &str = "clouds_fs";
/// The 2D views', whichever renderer the 3D view has.
const FLAT: [&str; 4] = ["grid_fs", "colour_fs", "wire_fs", "mark_fs"];

/// Threads that make pipelines while someone waits for a picture.
fn threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).clamp(1, 4)
}

/// Whether a picture of `renderer`'s draws with Classic's `name`.
fn of(renderer: Lighting, name: &str) -> bool {
    renderer == Lighting::Simple || FLAT.contains(&name)
}

/// While the map is read: what its first picture will surely want.
fn first(later: &crate::later::Device, renderer: Lighting, graphics: &Graphics) {
    later.make(threads(), |name| {
        let its = of(renderer, name) && !graphics.leaves_out(name);
        (its && FIRST.contains(&name)).then_some(0)
    });
}

/// The map is read, its pictures go to the card: the rest of Classic's, if
/// it is what draws, the ground's and the clouds' only if the map has any.
pub fn for_map(gfx: &Gfx, terrain: bool, clouds: bool) {
    gfx.later.make(threads(), |name| {
        if gfx.leaves_out(name) {
            return None;
        }
        let ground = TERRAIN.contains(&name);
        let its = of(gfx.wanted(), name) && (clouds || name != CLOUDS);
        (its && (terrain || !ground)).then_some(ground.into())
    });
}

/// The first picture is out: the rest of Classic's, so that no first use of
/// it (Play, a switch back) waits; the ground's last. One thread more, for
/// nobody is waiting now (those still at the map's go on to these).
pub fn rest(gfx: &Gfx) {
    gfx.later.make(1, |name| {
        (!gfx.leaves_out(name)).then_some(TERRAIN.contains(&name).into())
    });
}

/// Advanced is being made: those of its pipelines that are `wanted`.
pub fn advanced(later: &crate::later::Device, wanted: impl Fn(&str) -> bool) {
    later.make(threads(), |name| wanted(name).then_some(0));
}

/// A script's run: all of Classic's before its first frame, and any that
/// fails ends it.
pub fn all(gfx: &Gfx) {
    gfx.later
        .make_all(2 * threads(), |name| !gfx.leaves_out(name));
}

type Seat = (wgpu::Surface<'static>, wgpu::SurfaceConfiguration);

pub struct Start {
    card: Receiver<Card>,
    /// (None: no window to draw to, `--no-window`.)
    seat: Sender<Option<Seat>>,
    thread: JoinHandle<Option<Gfx>>,
}

impl Start {
    /// `ini`: the settings, as this run takes them. None if there is no thread
    /// to be had.
    pub fn begin(ini: String) -> Option<Start> {
        let (to_main, card) = channel();
        let (seat, from_main) = channel();
        let thread = std::thread::Builder::new()
            .name("fio-gfx-start".into())
            .spawn(move || {
                let began = Instant::now();
                let card = Card::open(crate::gfx::instance(), None).ok()?;
                load_time("the graphics card opened", began);
                // (Automatic goes by the card: known from here on.)
                fio_app::machine::opened(&card.adapter.get_info());
                let graphics = Graphics::read(&ini);
                let lighting = fio_app::quality::possible(graphics.lighting());
                to_main.send(card.clone()).ok()?;
                let began = Instant::now();
                let mut gfx = Gfx::make(card);
                load_time("what is drawn with, but for the pipelines", began);
                first(&gfx.later, lighting, &graphics);
                gfx.set_lighting(lighting);
                if let Some((surface, config)) = from_main.recv().ok()? {
                    gfx.sit(surface, config);
                }
                Some(gfx)
            })
            .ok()?;
        Some(Start { card, seat, thread })
    }

    /// The renderer, drawing to `window`; None if this one cannot (its
    /// thread then ends by itself).
    fn finish(self, window: &Arc<Window>) -> Option<Gfx> {
        let card = self.card.recv().ok()?;
        let surface = card.instance.create_surface(window.clone()).ok()?;
        if !card.adapter.is_surface_supported(&surface) {
            return None;
        }
        let config = card.configure(&surface, window);
        self.seat.send(Some((surface, config))).ok()?;
        self.thread.join().ok()?
    }
}

/// The renderer for `window`: the one begun, or else one made now; or why
/// there is none.
pub fn finish(start: Option<Start>, window: &Arc<Window>) -> Result<Gfx, String> {
    match start.and_then(|s| s.finish(window)) {
        Some(gfx) => Ok(gfx),
        None => Gfx::new(window.clone()),
    }
}

/// The renderer with no window: it draws to its own targets only.
pub fn finish_unseen(start: Option<Start>) -> Result<Gfx, String> {
    let begun = start.and_then(|s| {
        s.seat.send(None).ok()?;
        s.thread.join().ok()?
    });
    match begun {
        Some(gfx) => Ok(gfx),
        None => Card::open(crate::gfx::instance(), None).map(Gfx::make),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names above are the shaders', and every pipeline of Classic's can
    /// be made.
    #[test]
    fn every_pipeline_is_made_and_the_first_are_among_them() {
        let Ok(card) = Card::open(crate::gfx::instance(), None) else {
            eprintln!("no adapter: skipped");
            return;
        };
        let gfx = Gfx::make(card);
        let names = gfx.later.names();
        for name in FIRST.iter().chain(&TERRAIN).chain(&FLAT).chain([&CLOUDS]) {
            assert!(names.iter().any(|n| n == name), "{name}");
        }
        // (Advanced's are made when it is picked: advanced_tests.rs.)
        assert!(!names.iter().any(|n| n.contains("_hd")), "{names:?}");
        all(&gfx);
    }
}
