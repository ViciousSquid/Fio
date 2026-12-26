//! A game's own code (`game/game.wasm` in its project and its `.fiopak`).
//!
//! The code is a WebAssembly module with no way out but the calls of
//! [`Host`], and reading its own data files ([`Files`]): no other file, no network, no clock, no other programs, and nothing
//! of Fio's memory. It has a budget of memory and of work for each call; over
//! it, or on any fault, the game's code stops, Fio says so, and the world
//! goes on.
//!
//! The parts:
//! * [`Game`]: what the simulation calls (`fio-sim` holds a `Box<dyn Game>`);
//! * [`Host`]: what a game may ask, which `fio-sim`'s `game_host` answers;
//! * the sandbox, which is a [`Game`] made from a module's bytes.
//!
//! Rules for all of it: an object is named by its UUID and looked up when it
//! is needed; the same map, input and code give the same result on every
//! machine; a write asked for by a game happens in the order asked for.

#![forbid(unsafe_code)]

pub mod sandbox;
pub mod testing;

pub use sandbox::{limits, Sandbox, HIT_KINDS};

/// Where a game's code is, in a project's folder and in a `.fiopak`.
pub const CODE_PATH: &str = "game/game.wasm";

/// Where a game's data files are, in a project's folder and in a `.fiopak`.
pub const DATA_PATH: &str = "game/data/";

/// A game's own data files, read only. Names are relative to [`DATA_PATH`],
/// with `/`. The list is made once, before the code starts, and does not
/// change while it plays. [`limits::DATA_FILES`], [`limits::DATA_FILE_BYTES`]
/// and [`limits::DATA_NAME`] say how much of it a game's code can see.
pub trait Files: Send + Sync {
    /// Every file's name, sorted by its bytes.
    fn names(&self) -> &[String];
    /// A file's bytes; `None` when there is none of exactly that name.
    fn read(&self, name: &str) -> Option<std::sync::Arc<[u8]>>;
}

/// The version of [`Host`] and [`Game`] a module says it was made for.
pub const API_VERSION: u32 = 1;

/// Something that happened, told to the game's code in the order it happened.
/// Objects are UUIDs, players the words wires use (`!player`, `!player2`),
/// nobody is empty.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// An object's output fired, of those listened to ([`Host::listen`]).
    Output { source: String, output: String, value: String, activator: String },
    /// A key the map gives the game went down or up (never a repeat), by the
    /// name Player Start's `game_keys` has it by.
    Key { player: String, key: String, down: bool },
}

/// A blow about to land, before armour and god mode.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Who is hurt: a monster's or Prop's UUID, or a player's word.
    pub victim: String,
    /// Who did it, as `victim`; empty when nobody did (a fall, a trigger).
    pub attacker: String,
    /// `bullet`, `melee`, `projectile`, `explosion`, `impact`, `fall`,
    /// `crush`, `trigger`, `fluid` or `command`.
    pub kind: &'static str,
    /// The weapon's id, or empty.
    pub weapon: String,
    pub damage: f64,
    /// The victim's health before it.
    pub health: f64,
    /// Where the blow comes from.
    pub from: [f64; 3],
}

/// The game's code, as the simulation has it. Called from one thread, at
/// fixed places of the tick.
pub trait Game: Send {
    /// Play began (after the player's start and the map's `OnMapStart`).
    fn start(&mut self, host: &mut dyn Host);
    /// Once a tick, after its events.
    fn tick(&mut self, host: &mut dyn Host, dt: f64);
    fn event(&mut self, host: &mut dyn Host, event: &Event);
    /// The damage that lands instead of `hit.damage`: 0 for none, below 0
    /// heals. In the middle of a tick, so with no [`Host`]: the code answers
    /// from what it keeps. A game that does not take part returns
    /// `hit.damage`, at no cost ([`Game::minds_hits`]).
    fn before_hit(&mut self, hit: &Hit) -> f64;
    /// Whether [`Game::before_hit`] need be called at all.
    fn minds_hits(&self) -> bool;
    /// What a saved game keeps of it, and that given back. A game that has
    /// stopped saves nothing.
    fn save(&mut self) -> Vec<u8>;
    fn load(&mut self, host: &mut dyn Host, state: &[u8]);
    /// Why the code was stopped, once: a fault, or over its budget.
    fn take_fault(&mut self) -> Option<String>;
    /// False once it has stopped: it is not called again.
    fn running(&self) -> bool;
}

/// What a line hit.
#[derive(Clone, Debug, PartialEq)]
pub struct RayHit {
    pub at: [f64; 3],
    pub distance: f64,
    /// The brush, thing or player hit; empty for terrain.
    pub what: String,
}

/// One that is near another, by their places in the lists given to
/// [`Host::near`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub from: u32,
    pub to: u32,
    pub distance: f32,
}

/// What [`Host::near`] found, and what it cost: pairs measured and lines of
/// sight drawn, the same on every machine. A line counts 1, and 1 more for
/// each whole 1,024 units of its length, since a long one costs more.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NearAnswer {
    pub found: Vec<Near>,
    pub measured: u64,
    pub lines: u64,
}

/// All that a game's code may ask of Fio. Nothing here reaches a file (what is
/// remembered, Fio puts in one of its own), the network or the clock. `who` is a UUID, or a player's word; an object that
/// is not there answers `None` or `false`, never a fault.
pub trait Host {
    /// The UUIDs of the objects of a type (`monster`), in the map's order;
    /// `""` for all; `player` for the players' words.
    fn find(&mut self, kind: &str) -> Vec<String>;
    /// How many [`Host::find`] would find, without making the list: what it
    /// costs is paid before it is made.
    fn count(&mut self, kind: &str) -> usize;
    fn position(&mut self, who: &str) -> Option<[f64; 3]>;
    /// A property, as a wire would read it.
    fn property(&mut self, who: &str, key: &str) -> Option<String>;
    /// As the console's `setprop`.
    fn set_property(&mut self, who: &str, key: &str, value: &str) -> bool;
    /// LogicState's live values (`sees:!player`, `distance:<uuid>`,
    /// `ground`, `fits:<uuid>`, `nearest:monster`), asked about `who`.
    fn value(&mut self, who: &str, key: &str) -> Option<String>;
    /// Fire an input, as a wire with no delay.
    fn input(&mut self, who: &str, input: &str, parameter: &str) -> bool;
    /// Run one console command line, held to what a map's LogicCommand may
    /// run. False when it may not. It runs after this tick, before the next one.
    fn command(&mut self, line: &str) -> bool;
    /// Walk a monster this tick, by its own body: steps, slopes, gravity and
    /// collisions. `x`, `z` is the way, at `speed` units a second.
    fn walk(&mut self, who: &str, x: f64, z: f64, speed: f64) -> bool;
    fn ray(&mut self, from: [f64; 3], to: [f64; 3], ignore: &str) -> Option<RayHit>;
    /// For each of `from`, in order, those of `to` within `radius`, nearest
    /// first, `most` of them at most (equal distances: by their place in
    /// `to`). Nobody is near themselves; who is not there is left out. With
    /// `sight`, only those with no wall, closed door or hill between: as the
    /// live value `sees:` draws its line, but whichever way they face.
    fn near(
        &mut self,
        from: &[String],
        to: &[String],
        radius: f64,
        most: u32,
        sight: bool,
    ) -> NearAnswer;
    /// Hear `output` of `who` from now on; `""` for either is every one.
    fn listen(&mut self, who: &str, output: &str);
    /// A line in the console, marked as the game's.
    fn log(&mut self, line: &str);
    /// 0 to 1, from the session's own seed, which saves keep.
    fn random(&mut self) -> f64;
    /// Seconds of Play, by ticks.
    fn time(&mut self) -> f64;
    /// What the game last had Fio remember, in this play or one before it;
    /// empty at first.
    fn remembered(&mut self) -> String;
    /// Remember this in place of what was: for the next play, whoever wins
    /// this one, and whatever saved game is loaded.
    fn remember(&mut self, text: &str);
}
