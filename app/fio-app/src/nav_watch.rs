//! Watching a scout. It has been everywhere long before anybody could follow
//! it, so once its mesh is in the map its way is shown (`fio_nav::Replay`):
//! where it is, and the lifts it rides, moving in the 3D and 2D views.
//!
//! It is only a show. The mesh is there from its first moment on, the lifts
//! are drawn elsewhere as a mover's preview is (`fio_app::preview::Carried`)
//! and the map is never written, so when it is stopped all is as it was. Any
//! change to the map or its navigation stops it.

use egui::Color32;
use fio_app::preview::Carried;
use fio_nav::replay::Now;
use fio_nav::Replay;
use fio_physics::MoverRuntime;

use crate::nav_ui::Seen;
use crate::ui::UiState;
use crate::App;

/// One scout that is watched.
struct Watched {
    flies: bool,
    colour: Color32,
    replay: Replay,
    /// The seconds since it began.
    at: f64,
    lifts: Option<Carried>,
}

/// The scouts that are watched: those who walk and those who fly go at the
/// same time.
#[derive(Default)]
pub(crate) struct Watch {
    all: Vec<Watched>,
    /// The time of the last frame.
    last: Option<f64>,
    /// The map and navigation it is of; `None`: as they are next.
    of: Option<Seen>,
}

impl Watch {
    pub fn on(&self) -> bool {
        !self.all.is_empty()
    }

    /// The scouts, each with its mesh's colour and whether it flies.
    pub fn scouts(&self) -> impl Iterator<Item = (Color32, bool, Now)> + '_ {
        let all = self.all.iter();
        all.filter_map(|w| Some((w.colour, w.flies, w.replay.now(w.at)?)))
    }

    /// The lifts that are drawn elsewhere. (Only those who walk ride.)
    pub fn lifts(&self) -> Option<&Carried> {
        self.all.iter().find_map(|w| w.lifts.as_ref())
    }

    /// `secs` later. Whether any is still to be seen.
    fn go(&mut self, secs: f64) -> bool {
        for w in &mut self.all {
            w.at += secs;
            if let Some(lifts) = &mut w.lifts {
                for (id, by) in w.replay.lifts(w.at) {
                    lifts.place(id, by);
                }
            }
        }
        self.all.retain(|w| w.at <= w.replay.secs());
        self.on()
    }
}

impl UiState {
    /// What the editor draws elsewhere than the map has it: a mover's preview,
    /// or the lifts of a scout that is watched.
    pub fn drawn_elsewhere(&self) -> Option<&dyn MoverRuntime> {
        let own = self.previews.brush().map(|p| p as &dyn MoverRuntime);
        own.or(self.nav.watch.lifts().map(|l| l as &dyn MoverRuntime))
    }
}

impl App {
    /// Show the way of a scout whose mesh was just put into the map.
    pub(crate) fn nav_watch(&mut self, colour: Color32, flies: bool, replay: Replay) {
        // (Another's may be on: this mesh is new to it.)
        self.ui.nav.watch.of = None;
        if replay.is_empty() || self.playing() {
            return;
        }
        let lifts = Carried::of(&self.ed.world, replay.lifts(0.0).map(|l| l.0));
        self.ui.nav.watch.all.push(Watched {
            flies,
            colour,
            replay,
            at: 0.0,
            lifts,
        });
    }

    /// Enough of it: every lift is where the map has it.
    pub(crate) fn nav_watch_stop(&mut self) {
        self.ui.nav.watch = Watch::default();
    }

    /// Each frame: a little further. `seen`: the map and navigation as they
    /// are now.
    pub(crate) fn nav_watch_on(&mut self, seen: Seen, now: f64, ctx: &egui::Context) {
        let watch = &mut self.ui.nav.watch;
        if !watch.on() {
            return;
        }
        if *watch.of.get_or_insert(seen) != seen {
            return self.nav_watch_stop();
        }
        let last = watch.last.replace(now).unwrap_or(now);
        // (Every view asks. And after a long wait it goes on from where it was.)
        let secs = match self.opts.max_frames {
            Some(_) if now > last => crate::TICK_DT,
            _ => (now - last).clamp(0.0, 0.1),
        };
        if !watch.go(secs) {
            self.nav_watch_stop();
        }
        ctx.request_repaint();
    }
}
