//! Play on a map that has no navigation: a scout nobody sent goes over it on
//! a thread of its own while the play goes on, and its meshes are used from
//! the moment they are there (`fio_nav::scouted`). They stay with the map,
//! marked as scouted, for somebody to edit or promote.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

use fio_nav::scouted::{self, Made, Order};
use fio_nav::{Kinds, Mesh, Navigation};

use crate::nav_ui::count;
use crate::App;

/// The console's category for its lines.
const CATEGORY: &str = "Navigation";

/// When the scout goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum When {
    /// Not at all: where a play is measured.
    #[default]
    Never,
    /// While the play goes on.
    Beside,
    /// Before its first tick: where the same play is wanted each time, and
    /// nobody waits for it (no window).
    First,
}

/// One that is out.
struct Out {
    hear: Receiver<Made>,
    stop: Arc<AtomicBool>,
    since: Instant,
    got: usize,
}

impl Drop for Out {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What App keeps of it from one map to the next.
#[derive(Default)]
pub(crate) struct Itself {
    pub when: When,
    out: Option<Out>,
    /// The meshes of the maps played since Fio started: a game's maps cannot
    /// be saved, and it comes back to them.
    had: HashMap<PathBuf, Vec<Mesh>>,
    /// The map was said to be too large, once.
    told: bool,
}

impl Itself {
    pub fn is_out(&self) -> bool {
        self.out.is_some()
    }

    /// Another map is open.
    pub fn elsewhere(self) -> Itself {
        Itself { out: None, told: false, ..self }
    }
}

/// This thread is to have only what the others leave.
fn stand_back() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    // SAFETY: it takes numbers, and is of the thread that calls it.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 15);
    }
    #[cfg(target_os = "macos")]
    // SAFETY: as above.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
    #[cfg(windows)]
    // SAFETY: as above; the handle is this thread's own, and needs no closing.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

fn whom(kinds: Kinds) -> &'static str {
    match (kinds.walkers, kinds.flyers) {
        (true, true) => "walkers and flyers",
        (false, true) => "flyers",
        _ => "walkers",
    }
}

impl App {
    /// The map's navigation for a play that begins, with what was scouted
    /// here before.
    pub(crate) fn nav_scouted_before(&self, nav: Option<Arc<Navigation>>) -> Option<Arc<Navigation>> {
        let had = self.nav_map_key().and_then(|p| self.ui.nav.itself.had.get(&p));
        let kinds = Kinds::of_monsters(&self.ed.world);
        let lacks = scouted::lacking(nav.as_deref(), kinds, None);
        let mine: Vec<&Mesh> = had.into_iter().flatten().filter(|m| lacks.has(m.flies())).collect();
        if mine.is_empty() || !self.nav_goes_itself() {
            return nav;
        }
        let mut all = nav.map_or_else(|| Navigation::of(Kinds::NONE), |n| (*n).clone());
        for m in mine {
            scouted::put(&mut all, m.clone());
        }
        Some(Arc::new(all))
    }

    fn nav_goes_itself(&self) -> bool {
        !self.shares_play() && self.ui.nav.itself.when != When::Never && self.ui.settings.prefs.scout_in_play && self.ui.nav.broken.is_none()
    }

    /// Between two frames' ticks, the session and the World at home: whether
    /// somebody lacks a mesh, and those that have been made since.
    pub(crate) fn nav_itself_see(&mut self) {
        if self.nav_goes_itself() {
            if let Some(s) = self.session.as_mut() {
                let order = s.nav_order(&self.ed.world);
                let large = self.ed.world.brushes.len() + self.ed.world.things.len() > scouted::MOST_OBJECTS;
                if large && !std::mem::replace(&mut self.ui.nav.itself.told, true) {
                    self.ui.console.log(CATEGORY, "This map is too large to be scouted while it is played: Tools > Navigation > Scout goes over it");
                }
                if let Some(order) = order {
                    self.nav_send(order);
                }
            }
        }
        let Some(mut out) = self.ui.nav.itself.out.take() else { return };
        loop {
            match out.hear.try_recv() {
                Ok(made) => {
                    out.got += 1;
                    let took = out.since.elapsed().as_secs_f64();
                    self.nav_itself_made(made, took);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        self.ui.nav.itself.out = Some(out);
    }

    fn nav_send(&mut self, order: Order) {
        // (Which of them are to be made is known when the map is looked at.)
        let kinds = scouted::lacking(order.nav.as_deref(), order.kinds, None);
        if kinds.any() {
            self.ui.console.log(CATEGORY, format!("Scouting the map for {}: until that is done they go straight for where they want to be", whom(kinds)));
        }
        let since = Instant::now();
        let stop = Arc::new(AtomicBool::new(false));
        if self.ui.nav.itself.when == When::First {
            let mut all = Vec::new();
            order.run(&stop, |made| all.push(made));
            for made in all {
                self.nav_itself_made(made, since.elapsed().as_secs_f64());
            }
            return;
        }
        let (say, hear) = std::sync::mpsc::channel();
        let halt = stop.clone();
        let run = move || {
            stand_back();
            order.run(&halt, |made| {
                let _ = say.send(made);
            });
        };
        match std::thread::Builder::new().name("scout".into()).spawn(run) {
            Ok(_) => self.ui.nav.itself.out = Some(Out { hear, stop, since, got: 0 }),
            Err(e) => self.ui.console.log("Warning", format!("The map is not scouted: {e}")),
        }
    }

    /// One is there: to the play, if it goes on, and to the map.
    fn nav_itself_made(&mut self, made: Made, took: f64) {
        let Made { mut mesh, left, places, missed } = made;
        // (In a game played with a person's own map its bots learn, as in the
        // game's own arenas.)
        mesh.learns = self.saves.guest.is_some();
        let who = whom(Kinds { walkers: !mesh.flies(), flyers: mesh.flies() });
        if mesh.nodes.is_empty() {
            self.ui.console.log(CATEGORY, format!("Scouted the map for {who}: there is nowhere to start from"));
            return;
        }
        // (A match on several machines goes on without: the others have none.
        // It is in the map, and so in the next that begins.)
        let shared = self.shares_play();
        let taken = match self.session.as_mut().filter(|_| !shared) {
            Some(s) => !s.give_meshes(&self.ed.world, std::slice::from_ref(&mesh)).is_empty(),
            None => true,
        };
        let mut nav = match &self.ed.navigation {
            Some(n) => (**n).clone(),
            None => Navigation::of(Kinds::NONE),
        };
        // (Somebody has made one of their own meanwhile.)
        if !taken || !scouted::put(&mut nav, mesh.clone()) {
            return;
        }
        // Not an undo step, as heat is none: nobody made it.
        self.ed.navigation = Some(Arc::new(nav));
        self.ui.nav.show.more();
        if let Some(place) = self.nav_map_key() {
            let had = self.ui.nav.itself.had.entry(place).or_default();
            had.retain(|m| m.id != mesh.id);
            had.push(mesh.clone());
        }
        let matter = missed.iter().filter(|m| m.matters).count();
        let not = match matter {
            _ if left.full => ", round the players only: the map is larger than a scout goes over by itself".into(),
            0 => String::new(),
            n => format!(", {} not reached", count(n, "area")),
        };
        let line = format!("Scouted the map for {who}: {}, {} from {}{not} ({took:.1} s). It is in Tools > Navigation, to edit or to promote", count(mesh.nodes.len(), "node"), count(mesh.links.len(), "link"), count(places, "place"));
        self.ui.console.log(CATEGORY, line);
        self.nav_missed(&mesh.id, missed);
    }
}
