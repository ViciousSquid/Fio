//! A game's own code in the app: which one Play gets, what is told of it,
//! and what goes along to the next world (`fio_app::game_code`).

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fio_app::console::ToastLevel;
use fio_app::game_code::{self, Cache, Carried, Home};
use fio_format::game_data::GameData;
use fio_game::Files;

use crate::loading::{Source, Then};
use crate::App;

#[derive(Default)]
pub(crate) struct GameCode {
    pub cache: Cache,
    /// The game whose level changer made the open, untitled world.
    pub made_by: Option<Home>,
    /// What a game saved as it left a world, for the Play that starts next.
    pub carry: Option<(Home, Vec<u8>)>,
    /// What the code of this Play may read: listed as it began, and the same
    /// in all its worlds.
    pub data: Option<(Home, Arc<GameData>)>,
    /// That, for the next Play: this one gone on to another world.
    pub goes_on: Option<(Home, Arc<GameData>)>,
    /// How many files that would be, counted then, for the Export window.
    counted: Option<(Home, Instant, Result<usize, String>)>,
    /// The project whose code was told of last.
    told_of: Option<PathBuf>,
    /// That it stopped was told in this Play.
    stop_told: bool,
    /// Play waits for its code to be compiled.
    starting: Option<(Home, Receiver<()>)>,
}

impl App {
    fn project_home(&self, map: &std::path::Path) -> Option<Home> {
        game_code::project_of(&self.root, map, fio_app::user_paths::is_packaged()).map(Home::Project)
    }

    /// Whose code the open world is played with: the open package's, else
    /// the map's own project's. (Not whether there is any.)
    pub(crate) fn game_home(&self) -> Option<Home> {
        match (&self.package, &self.ed.path) {
            (Some(p), _) => Some(Home::Package(p.clone())),
            (None, Some(map)) => self.project_home(map),
            (None, None) => self.game_code.made_by.clone(),
        }
    }

    /// Another world is open, or none, or its code is not to run: what was
    /// compiled for a game that is no longer here goes.
    pub(crate) fn let_go_of_code(&mut self) {
        let home = self.game_home().filter(|h| self.ui.settings.prefs.run_game_code && h.size().is_some());
        // (Nor what the next match on this map needs.)
        self.game_code.cache.keep_only(home.as_ref().or(self.own_match.code.as_ref()));
        self.game_code.counted = None;
        if self.session.is_none() {
            self.game_code.data = None;
        }
    }

    /// The code to compile while the map is read, if it is read to be played.
    pub(crate) fn code_to_prepare(&self, source: &Source, then: &Then) -> Option<Home> {
        let plays = match then {
            Then::Open => false,
            Then::Save(_) | Then::Match | Then::Shared => true,
            Then::Package => !self.packages_open_in_editor(),
            Then::Level { .. } => self.playing(),
        };
        let home = match source {
            Source::Package(p, _) | Source::Guest(p, _) => Some(Home::Package(p.clone())),
            Source::File(map) => self.project_home(map),
        };
        home.filter(|_| plays && self.ui.settings.prefs.run_game_code)
    }

    /// Before Play is started by hand: true when its code is to be compiled
    /// first, on a thread; Play then starts by itself ([`App::poll_game_code`]).
    pub(crate) fn wait_for_code(&mut self) -> bool {
        if self.game_code.starting.is_some() {
            return true;
        }
        if self.playing() || self.window.is_none() || self.opts.max_frames.is_some() || !self.ui.settings.prefs.run_game_code {
            return false;
        }
        self.sim_home();
        let Some(home) = self.game_home().filter(|h| self.game_code.cache.slow(h)) else { return false };
        let (tx, rx) = channel();
        let (cache, of, ctx) = (self.game_code.cache.clone(), home.clone(), self.egui_ctx.clone());
        let spawned = std::thread::Builder::new().name("fio-game-code".into()).spawn(move || {
            cache.prepare(&of);
            let _ = tx.send(());
            ctx.request_repaint();
        });
        if spawned.is_err() {
            return false;
        }
        self.ui.status = "Preparing the game's code".into();
        self.game_code.starting = Some((home, rx));
        true
    }

    /// Once a frame.
    pub(crate) fn poll_game_code(&mut self) {
        let Some((_, rx)) = &self.game_code.starting else { return };
        if matches!(rx.try_recv(), Err(TryRecvError::Empty)) {
            return;
        }
        let Some((home, _)) = self.game_code.starting.take() else { return };
        self.sim_home();
        // (Another map may have been opened meanwhile.)
        if !self.playing() && self.loading.is_none() && self.game_home() == Some(home) {
            self.toggle_play();
        } else {
            self.let_go_of_code();
        }
    }

    /// What the game in Play would take to another world.
    pub(crate) fn game_leaves(&mut self) -> Option<(Home, Vec<u8>)> {
        let home = self.game_home()?;
        let game = self.session.as_mut()?.game.as_mut().filter(|g| g.running())?;
        Some((home, game.save())).filter(|(_, state)| !state.is_empty())
    }

    /// Play has started: its game's code goes in, if it has any and may run.
    pub(crate) fn give_game_code(&mut self) {
        let carry = self.game_code.carry.take();
        self.game_code.stop_told = false;
        self.game_code.data = None;
        let data = self.game_code.goes_on.take();
        if self.session.is_none() {
            return;
        }
        let Some(home) = self.game_home().filter(|h| h.size().is_some()) else { return self.let_go_of_code() };
        if !self.ui.settings.prefs.run_game_code {
            self.let_go_of_code();
            let text = "This game's own code was not run: it is turned off in Settings > Play Modes";
            return self.ui.console.log("Warning", text);
        }
        let data = match data.filter(|(of, _)| *of == home) {
            Some((_, data)) => Ok(data),
            None => home.data().map(|mut data| {
                if let Home::Package(p) = &home {
                    data.say(crate::guest_map::LIST, || self.guests_listed(p));
                    self.say_own_match(&mut data);
                    // (In a match on several machines, what the host's are.)
                    for (name, text) in self.net.play.given.iter().flat_map(|g| &g.data) {
                        data.say(name, || text.clone());
                    }
                }
                if !data.warnings.is_empty() {
                    let text = format!("The game's data: {} left out", data.warnings.len());
                    self.ui.console.group("Warning", text, data.warnings.clone());
                }
                Arc::new(data)
            }),
        };
        let made = data.and_then(|data| {
            self.game_code.data = Some((home.clone(), data.clone()));
            self.game_code.cache.game(&home, data)
        });
        match made {
            Ok(Some(game)) => {
                self.tell_project_code(&home);
                let game = match carry {
                    Some((from, state)) if from == home => Box::new(Carried::new(game, state)),
                    _ => game,
                };
                if let Some(s) = self.session.as_mut() {
                    s.game = Some(game);
                }
            }
            Ok(None) => {}
            Err(e) => self.game_trouble(format!("This game's own code was not run: {e}")),
        }
    }

    /// A project from elsewhere has code of its own, which runs now: what
    /// that is, once.
    fn tell_project_code(&mut self, home: &Home) {
        let Home::Project(dir) = home else { return };
        if *dir != self.root && self.game_code.told_of.as_ref() != Some(dir) {
            self.game_code.told_of = Some(dir.clone());
            self.say(ToastLevel::Info, game_code::SAYS.into());
            self.over_the_game(game_code::SAYS_SHORT);
        }
    }

    /// The console and its toasts are out of sight in Play: a line of 50
    /// characters at most, over the game.
    pub(crate) fn over_the_game(&mut self, line: &str) {
        let now = self.play_hud.now();
        self.play_hud.messages.show(1, line, now);
    }

    /// Once a frame of Play, the session here: that the code stopped is told,
    /// once; the world goes on without it.
    pub(crate) fn tell_game_fault(&mut self) {
        let Some(game) = self.session.as_mut().and_then(|s| s.game.as_mut()) else { return };
        match game.take_fault() {
            Some(why) => {
                self.game_code.stop_told = true;
                self.game_trouble(format!("The game's own code stopped: {why}"));
            }
            // (The simulation has put why in the console.)
            None if !game.running() && !self.game_code.stop_told => {
                self.game_code.stop_told = true;
                self.say(ToastLevel::Error, "The game's own code stopped: the console says why".into());
                self.over_the_game("This game's own code is not running");
            }
            None => {}
        }
    }

    fn game_trouble(&mut self, text: String) {
        self.ui.console.log("Error", text.clone());
        self.say(ToastLevel::Error, text);
        self.over_the_game("This game's own code is not running");
    }

    /// A package was opened: what it is, if it has code of its own.
    pub(crate) fn tell_package_code(&mut self) {
        let Some(p) = &self.package else { return };
        if p.code.is_none() {
            if p.names.contains(fio_game::CODE_PATH) {
                let text = format!("{} in this package is not run: the package does not say that it is the game's code", fio_game::CODE_PATH);
                self.ui.console.log("Warning", text);
            }
        } else if self.ui.settings.prefs.run_game_code {
            if self.kiosk.on {
                // The console is out of sight.
                self.ui.console.log("Info", game_code::SAYS);
                self.over_the_game(game_code::SAYS_SHORT);
            } else {
                self.say(ToastLevel::Info, game_code::SAYS.into());
            }
        }
    }

    /// The line on the Export window, when there is code to go along.
    pub(crate) fn export_code_line(&mut self) -> Option<String> {
        let home = self.game_home()?;
        let size = home.size()?;
        let fresh = |(of, at, _): &(Home, Instant, _)| *of == home && at.elapsed() < Duration::from_secs(3);
        if !self.game_code.counted.as_ref().is_some_and(fresh) {
            let count = home.data().map(|d| d.names().len());
            self.game_code.counted = Some((home, Instant::now(), count));
        }
        let code = format!("This game has its own code ({}, {} KB)", fio_game::CODE_PATH, size.div_ceil(1024));
        Some(match self.game_code.counted.as_ref().map(|c| &c.2) {
            Some(Ok(0)) | None => format!("{code}, which goes into the package."),
            Some(Ok(n)) => format!("{code} and {n} file(s) for it to read (all of {}), which go into the package.", fio_game::DATA_PATH),
            Some(Err(e)) => format!("{code}. {e}."),
        })
    }
}
