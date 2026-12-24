//! The renderer made while the map is read: a thread opens the graphics card
//! and makes all that needs no window ([`Gfx::make`]), and has the pipelines
//! of the first picture made. When the window is there, [`Start::finish`]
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
use fio_app::renderers::Renderer;

use crate::gfx::{Card, Gfx, Seat};
use crate::later::load_time;

/// What nearly every map's first picture draws with, by the name of the
/// fragment shader (Advanced's own end in `_hd`). Others the map needs come
/// from [`for_map`], and whatever none of these names is made when it is
/// drawn with: a name missing here costs time, nothing else.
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
/// ... and Advanced's finishing passes (hd_post.rs).
const FINISH: [&str; 10] = [
    "ao_fs",
    "ao_blur_fs",
    "mip0_fs",
    "mip_fs",
    "resolve_fs",
    "bloom_down0_fs",
    "bloom_down_fs",
    "bloom_up_fs",
    "compose_fs",
    "fxaa_fs",
];
/// The ground's (passes/terrain.rs): by far the slowest to make.
const TERRAIN: [&str; 3] = ["ground_fs", "skirt_fs", "grass_fs"];
/// The clouds' (passes/sky.rs), over a panorama or the plain background.
const CLOUDS: &str = "clouds_fs";
/// The 2D views', whichever renderer the 3D view has.
const FLAT: [&str; 4] = ["grid_fs", "colour_fs", "wire_fs", "mark_fs"];

/// Threads that make pipelines while someone waits for a picture.
fn threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).clamp(1, 4)
}

/// Whether `name` is `renderer`'s; its name without the `_hd`.
fn of(renderer: Renderer, name: &str) -> (bool, &str) {
    let advanced = renderer == Renderer::Advanced;
    match name.strip_suffix("_hd") {
        Some(name) => (advanced, name),
        None if FINISH.contains(&name) => (advanced, name),
        None => (!advanced || FLAT.contains(&name), name),
    }
}

/// While the map is read: what its first picture will surely want.
fn first(later: &crate::later::Device, renderer: Renderer, graphics: &Graphics) {
    later.make(threads(), |name| {
        if graphics.leaves_out(name) {
            return None;
        }
        let (its, name) = of(renderer, name);
        (its && (FIRST.contains(&name) || FINISH.contains(&name))).then_some(0)
    });
}

/// The map is read, its pictures go to the card: the rest of the renderer's,
/// the ground's and the clouds' only if the map has any.
pub fn for_map(gfx: &Gfx, terrain: bool, clouds: bool) {
    gfx.later.make(threads(), |name| {
        if gfx.leaves_out(name) {
            return None;
        }
        let (its, name) = of(gfx.renderer(), name);
        let ground = TERRAIN.contains(&name);
        (its && (terrain || !ground) && (clouds || name != CLOUDS)).then_some(ground.into())
    });
}

/// The first picture is out: everything else, so that no first use of it
/// (Play, the other renderer) waits; the ground's last. One thread more, for
/// nobody is waiting now (those still at the map's go on to these).
pub fn rest(gfx: &Gfx) {
    gfx.later.make(1, |name| {
        if gfx.leaves_out(name) {
            return None;
        }
        let name = name.strip_suffix("_hd").unwrap_or(name);
        Some(TERRAIN.contains(&name).into())
    });
}

/// A script's run: all of them before its first frame, and any that fails
/// ends it.
pub fn all(gfx: &Gfx) {
    gfx.later
        .make_all(2 * threads(), |name| !gfx.leaves_out(name));
}

pub struct Start {
    card: Receiver<Card>,
    seat: Sender<Seat>,
    thread: JoinHandle<Option<Gfx>>,
}

impl Start {
    /// None if there is no thread to be had.
    pub fn begin(renderer: Renderer, graphics: Graphics) -> Option<Start> {
        let (to_main, card) = channel();
        let (seat, from_main) = channel();
        let thread = std::thread::Builder::new()
            .name("fio-gfx-start".into())
            .spawn(move || {
                let began = Instant::now();
                let card = Card::open(wgpu::Instance::default(), None)?;
                load_time("the graphics card opened", began);
                to_main.send(card.clone()).ok()?;
                let began = Instant::now();
                Gfx::make(card, |later| {
                    load_time("what is drawn with, but for the pipelines", began);
                    first(later, renderer, &graphics);
                    from_main.recv().ok()
                })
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
        self.seat.send((Some(surface), config)).ok()?;
        self.thread.join().ok()?
    }
}

/// The renderer for `window`: the one begun, or else one made now.
pub fn finish(start: Option<Start>, window: &Arc<Window>) -> Gfx {
    start
        .and_then(|s| s.finish(window))
        .unwrap_or_else(|| Gfx::new(window.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names above are the shaders', and every pipeline Fio has can be
    /// made.
    #[test]
    fn every_pipeline_is_made_and_the_first_are_among_them() {
        let Some(card) = Card::open(wgpu::Instance::default(), None) else {
            eprintln!("no adapter: skipped");
            return;
        };
        let made = Gfx::make(card, |later| {
            let names = later.names();
            let has = |name: &str| names.iter().any(|n| n == name);
            for name in FIRST.iter().chain(&TERRAIN).chain([&CLOUDS]) {
                assert!(has(name), "{name}");
                let flat = FLAT.contains(name);
                assert_eq!(has(&format!("{name}_hd")), !flat, "{name}_hd");
            }
            for name in FINISH {
                assert!(has(name), "{name}");
            }
            // Each is one renderer's, or both's.
            for name in &names {
                let [classic, advanced] =
                    [Renderer::Classic, Renderer::Advanced].map(|r| of(r, name).0);
                assert!(classic || advanced, "{name}");
            }
            later.make_all(2 * threads(), |_| true);
            None
        });
        assert!(made.is_none(), "no window, no renderer");
    }
}
