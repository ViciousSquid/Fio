//! Write a game for Fio in Rust: implement [`Game`], name it with [`game!`],
//! build for `wasm32-unknown-unknown`, and put the file in the project as
//! `game/game.wasm`. `sdk/README.md` goes through it.
//!
//! ```
//! use fio_game_sdk::{game, Fio, Game, Object};
//!
//! #[derive(Default)]
//! struct Greeter {
//!     greeted: bool,
//! }
//!
//! impl Game for Greeter {
//!     fn key(&mut self, fio: &Fio, _player: Object, key: &str, down: bool) {
//!         if down && !self.greeted {
//!             fio.log(&format!("Hello: that was {key}."));
//!             self.greeted = true;
//!         }
//!     }
//! }
//!
//! game!(Greeter);
//! ```

use std::borrow::Cow;

mod calls;
#[doc(hidden)]
pub mod entry;

/// The version of Fio's game calls this is made for.
pub const API_VERSION: i32 = 1;

/// An object of the world, or a player: a small number that stands for its
/// UUID while the game runs. To keep one in a saved game, keep its
/// [`Fio::name`] and turn that back with [`Fio::object`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct Object(i32);

impl Object {
    /// Nobody.
    pub const NONE: Object = Object(0);

    pub fn is_none(self) -> bool {
        self == Self::NONE
    }
}

/// What did a [`Hit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitKind {
    /// One this SDK is too old to know.
    Other,
    Bullet,
    Melee,
    Projectile,
    Explosion,
    Impact,
    Fall,
    Crush,
    Trigger,
    Fluid,
    Command,
}

/// A blow about to land, before armour.
#[derive(Clone, Copy, Debug)]
pub struct Hit<'a> {
    pub victim: Object,
    /// [`Object::NONE`] when nobody did it: a fall, a trigger.
    pub attacker: Object,
    pub kind: HitKind,
    /// The weapon's id, or empty.
    pub weapon: &'a str,
    pub damage: f64,
    /// The victim's health before it.
    pub health: f64,
    /// Where the blow comes from.
    pub from: [f64; 3],
}

/// What a [`Fio::ray`] met.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub at: [f64; 3],
    pub distance: f64,
    /// [`Object::NONE`] for terrain.
    pub what: Object,
}

/// One found by [`Fio::near`] or [`Fio::sees`]: the places in the two lists
/// given, and how far they are from each other.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Near {
    pub from: u32,
    pub to: u32,
    pub distance: f32,
}

/// A game. It is made with `Default` when it is first needed, and there is
/// one of it for as long as Play lasts. All of these are optional.
#[allow(unused_variables)]
pub trait Game: Default + 'static {
    /// Play has begun.
    fn start(&mut self, fio: &Fio) {}

    /// Once a tick, `dt` seconds after the last, after the tick's events.
    fn tick(&mut self, fio: &Fio, dt: f64) {}

    /// An output fired, of those asked for with [`Fio::listen`].
    fn output(&mut self, fio: &Fio, source: Object, output: &str, value: &str, activator: Object) {}

    /// A key went down or up: one that the map's Player Start lists in its
    /// `game_keys`. Letters are capitals (`G`); others are as `Tab`, `PageUp`
    /// and `Mouse1`.
    fn key(&mut self, fio: &Fio, player: Object, key: &str, down: bool) {}

    /// The damage to do instead of `hit.damage`: 0 for none, below 0 heals.
    /// Asked in the middle of a tick, so there is no [`Fio`] to ask: answer
    /// from what the game keeps. Only called for `game!(MyGame, before_hit)`.
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        hit.damage
    }

    /// What a saved game is to keep, up to 16 MB. No [`Fio`] here either, so
    /// keep the names of objects, not the [`Object`]s, as they are met.
    ///
    /// Either bytes made now (`bytes.into()`, of a `Vec<u8>`), or, for a big
    /// state, ones the game has ready (`Cow::Borrowed(&self.state)`): those
    /// are not copied here, and cost nothing.
    fn save(&mut self) -> Cow<'_, [u8]> {
        Cow::Borrowed(&[])
    }

    /// That given back, to a game newly made. Listen again here: `start` is
    /// for a game begun from its beginning.
    fn load(&mut self, fio: &Fio, state: &[u8]) {}

    /// In a helper ([`Fio::helpers`]), which is another of this game, made
    /// with `Default` and never started: do a job and give its answer. There
    /// is no [`Fio`] here: what it has to know is in the job.
    fn help(&mut self, job: &[u8]) -> Vec<u8> {
        Vec::new()
    }

    /// The answer to a job given with [`Fio::give`] in the tick before: they
    /// come just before [`Game::tick`], helper by helper, in the order the
    /// jobs were given.
    fn helped(&mut self, fio: &Fio, helper: u32, answer: &[u8]) {}
}

/// The world, for as long as a call lasts. An object that is not there, or
/// something Fio will not do, is `None` or `false`, never a fault.
pub struct Fio(());

/// Most names, values and lines are shorter than this.
const ROOM: usize = 256;

impl Fio {
    /// The objects of a type (`monster`), in the map's order; `""` for all,
    /// `player` for the players.
    pub fn find(&self, kind: &str) -> Vec<Object> {
        let mut found = Vec::new();
        self.find_into(kind, &mut found);
        found
    }

    /// [`Fio::find`] into a list used before, so that none is made.
    pub fn find_into(&self, kind: &str, found: &mut Vec<Object>) {
        found.resize(found.capacity().max(64), Object::NONE);
        let count = calls::find(kind, found);
        let fitted = count <= found.len();
        found.resize(count, Object::NONE);
        if !fitted {
            calls::answer(found);
        }
    }

    /// Where an object is.
    pub fn position(&self, who: Object) -> Option<[f64; 3]> {
        let mut at = [0.0; 3];
        calls::position(who, &mut at).then_some(at)
    }

    /// Where many objects are, in one call: far quicker than one by one.
    /// `places` becomes as long as `whos`.
    pub fn positions(&self, whos: &[Object], places: &mut Vec<Option<[f64; 3]>>) {
        let mut numbers = vec![[f64::NAN; 3]; whos.len()];
        calls::positions(whos, &mut numbers);
        places.clear();
        places.extend(
            numbers
                .into_iter()
                .map(|at| (!at[0].is_nan()).then_some(at)),
        );
    }

    /// A property, as text.
    pub fn property(&self, who: Object, key: &str) -> Option<String> {
        text(|room| calls::property(who, key, room))
    }

    /// A property that is a number.
    pub fn number(&self, who: Object, key: &str) -> Option<f64> {
        self.property(who, key)?.trim().parse().ok()
    }

    pub fn set_property(&self, who: Object, key: &str, value: &str) -> bool {
        calls::set_property(who, key, value)
    }

    /// A live value, as LogicState has them, asked about `who`:
    /// `sees:!player`, `distance:<uuid>`, `ground`, `nearest:monster`.
    pub fn value(&self, who: Object, key: &str) -> Option<String> {
        text(|room| calls::value(who, key, room))
    }

    /// Fire an input, as a wire does.
    pub fn input(&self, who: Object, input: &str, parameter: &str) -> bool {
        calls::input(who, input, parameter)
    }

    /// Run one console command, of those a map may run.
    pub fn command(&self, line: &str) -> bool {
        calls::command(line)
    }

    /// Walk a monster this tick, the way `x`, `z`, at `speed` units a second.
    pub fn walk(&self, who: Object, x: f64, z: f64, speed: f64) -> bool {
        calls::walk(who, x, z, speed)
    }

    /// What a line between two places meets first, other than `ignore`.
    pub fn ray(&self, from: [f64; 3], to: [f64; 3], ignore: Object) -> Option<RayHit> {
        let (at, distance, what) = calls::ray([from, to], ignore)?;
        Some(RayHit { at, distance, what })
    }

    /// Who is near, for many at once: for each of `from`, in order, those of
    /// `to` within `radius`, nearest first, `most` of them at most. Nobody is
    /// near themselves, and the two lists may be the same one.
    ///
    /// `found` is emptied first; keep it from tick to tick. False, with
    /// nothing found, when more was asked than Fio takes: 4,096 in each list,
    /// 64 for `most`.
    pub fn near(
        &self,
        from: &[Object],
        to: &[Object],
        radius: f64,
        most: u32,
        found: &mut Vec<Near>,
    ) -> bool {
        near([from, to], radius, most, false, found)
    }

    /// [`Fio::near`], but only those with nothing between that hides them,
    /// whichever way they face. Also false when `to` and `radius` together
    /// are too much: `to`'s length times (1 + `radius` / 1,024) may be 40,000.
    pub fn sees(
        &self,
        from: &[Object],
        to: &[Object],
        radius: f64,
        most: u32,
        found: &mut Vec<Near>,
    ) -> bool {
        near([from, to], radius, most, true, found)
    }

    /// Have [`Game::output`] told of an output; [`Object::NONE`] for any
    /// object's, `""` for any output.
    pub fn listen(&self, who: Object, output: &str) -> bool {
        calls::listen(who, output)
    }

    /// A line in the console.
    pub fn log(&self, line: &str) {
        calls::log(line);
    }

    /// From 0 up to 1: the same in the same play, on every machine.
    pub fn random(&self) -> f64 {
        calls::random()
    }

    /// What the game last had Fio remember ([`Fio::remember`]), in this play
    /// or in one before it, on this computer; empty at first. It may be from
    /// an older version of the game: leave out what makes no sense.
    pub fn remembered(&self) -> String {
        text(calls::remembered).unwrap_or_default()
    }

    /// Have Fio remember up to 256 KB of text, in place of what it did:
    /// what is to outlast this play, like a record, or what the bots have
    /// learned. It is not part of a saved game, so loading an old one
    /// forgets nothing. `false`: too long.
    pub fn remember(&self, text: &str) -> bool {
        calls::remember(text)
    }

    /// Seconds of Play.
    pub fn time(&self) -> f64 {
        calls::time()
    }

    /// The object of a UUID, or of a player's word (`!player`). It need not
    /// be in the world.
    pub fn object(&self, name: &str) -> Object {
        calls::object(name)
    }

    /// The UUID of an object, or a player's word.
    pub fn name(&self, who: Object) -> Option<String> {
        text(|room| calls::name(who, room))
    }

    /// Have up to 8 helpers, which think on other cores. Once, in
    /// [`Game::start`] and in [`Game::load`]; false anywhere else.
    pub fn helpers(&self, count: u32) -> bool {
        calls::helpers(count)
    }

    /// Give a helper (the first is 0) a job for [`Game::help`]; its answer
    /// comes to [`Game::helped`] in the next tick. False when there is no
    /// such helper, in [`Game::load`], or when the tick's jobs are over 1 MB
    /// or 1,000.
    pub fn give(&self, helper: u32, job: &[u8]) -> bool {
        calls::give(helper, job)
    }

    /// The names of the game's own data files, those in `game/data`, in
    /// order: `levels/one.txt`.
    pub fn data_names(&self) -> Vec<String> {
        let mut all = Vec::new();
        let mut room = [0; 4096];
        loop {
            let len = calls::data_names(all.len(), &mut room);
            all.extend_from_slice(&room[..len]);
            if len < room.len() {
                break;
            }
        }
        all.split(|b| *b == 0)
            .filter(|name| !name.is_empty())
            .filter_map(|name| String::from_utf8(name.to_vec()).ok())
            .collect()
    }

    /// A data file, whole. The name has to be one of [`Fio::data_names`] to
    /// the letter; any other is `None`.
    pub fn data(&self, name: &str) -> Option<Vec<u8>> {
        let mut bytes = vec![0; calls::data_size(name)?];
        let len = calls::data_read(name, 0, &mut bytes)?;
        bytes.truncate(len);
        Some(bytes)
    }

    /// A data file that is text: `None` as well when it is not UTF-8.
    pub fn data_text(&self, name: &str) -> Option<String> {
        String::from_utf8(self.data(name)?).ok()
    }

    /// Part of a data file, from byte `offset` on, for one too big to have
    /// whole: how many bytes of `room` were filled, 0 past the end.
    pub fn data_part(&self, name: &str, offset: usize, room: &mut [u8]) -> Option<usize> {
        calls::data_read(name, offset, room)
    }
}

fn near(lists: [&[Object]; 2], radius: f64, most: u32, sight: bool, found: &mut Vec<Near>) -> bool {
    found.resize(found.capacity().max(64), Near::default());
    let count = calls::near(lists, radius, most, sight, found);
    let fitted = count.unwrap_or(0) <= found.len();
    found.resize(count.unwrap_or(0), Near::default());
    if !fitted {
        calls::answer(found);
    }
    count.is_some()
}

/// Text that `call` gives the length of, written when there was room.
fn text(call: impl FnOnce(&mut [u8]) -> Option<usize>) -> Option<String> {
    let mut room = [0; ROOM];
    let len = call(&mut room)?;
    let bytes = match room.get(..len) {
        Some(bytes) => bytes.to_vec(),
        None => {
            let mut bytes = vec![0; len];
            calls::answer(&mut bytes);
            bytes
        }
    };
    String::from_utf8(bytes).ok()
}

/// Make a type that is a [`Game`] the game of this crate. With `before_hit`
/// after it, that is asked of every blow; without, blows cost nothing.
#[macro_export]
macro_rules! game {
    (@before_hit $entry:ident) => {
        #[no_mangle]
        #[allow(clippy::too_many_arguments)]
        extern "C" fn fio_before_hit(
            victim: i32,
            attacker: i32,
            kind: i32,
            _weapon: i32,
            len: i32,
            damage: f64,
            health: f64,
            x: f64,
            y: f64,
            z: f64,
        ) -> f64 {
            $entry.with(|game| game.before_hit([victim, attacker, kind, len], [damage, health, x, y, z]))
        }
    };
    ($game:ty $(, $hits:ident)?) => {
        const _: () = {
            ::std::thread_local! {
                static GAME: $crate::entry::Entry<$game> = $crate::entry::Entry::default();
            }

            #[no_mangle]
            extern "C" fn fio_api() -> i32 {
                $crate::entry::begin()
            }

            #[no_mangle]
            extern "C" fn fio_alloc(len: i32) -> i32 {
                $crate::entry::alloc(len)
            }

            #[no_mangle]
            extern "C" fn fio_start() {
                GAME.with(|game| game.start())
            }

            #[no_mangle]
            extern "C" fn fio_tick(dt: f64) {
                GAME.with(|game| game.tick(dt))
            }

            #[no_mangle]
            extern "C" fn fio_event(kind: i32, who: i32, by: i32, _text: i32, name: i32, value: i32) {
                GAME.with(|game| game.event([kind, who, by, name, value]))
            }

            #[no_mangle]
            extern "C" fn fio_save() -> i64 {
                GAME.with(|game| game.save())
            }

            #[no_mangle]
            extern "C" fn fio_load(_state: i32, len: i32) {
                GAME.with(|game| game.load(len))
            }

            #[no_mangle]
            extern "C" fn fio_help(_job: i32, len: i32) -> i64 {
                GAME.with(|game| game.help(len))
            }

            #[no_mangle]
            extern "C" fn fio_helped(helper: i32, _answer: i32, len: i32) {
                GAME.with(|game| game.helped(helper, len))
            }

            $($crate::game!(@$hits GAME);)?
        };
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Echo(Vec<String>);

    impl Game for Echo {
        fn output(
            &mut self,
            _: &Fio,
            source: Object,
            output: &str,
            value: &str,
            activator: Object,
        ) {
            self.0
                .push(format!("{source:?} {output} {value} {activator:?}"));
        }
        fn key(&mut self, _: &Fio, _: Object, key: &str, down: bool) {
            self.0.push(format!("{key} {down}"));
        }
        fn before_hit(&mut self, hit: &Hit) -> f64 {
            hit.damage + hit.weapon.len() as f64
        }
        fn save(&mut self) -> Cow<'_, [u8]> {
            self.0.join("\n").into_bytes().into()
        }
        fn load(&mut self, _: &Fio, state: &[u8]) {
            self.0.push(String::from_utf8_lossy(state).into_owned());
        }
    }

    /// Off WebAssembly an address does not fit what Fio is given, but the
    /// lengths and what is done with them are the same.
    #[test]
    fn the_entries_take_text_apart() {
        let entry = entry::Entry::<Echo>::default();
        entry::fill(b"OnUse7");
        entry.event([1, 5, 6, 5, 1]);
        entry::fill("é".as_bytes());
        entry.event([3, 1, 0, 2, 0]);
        entry::fill(b"club");
        assert_eq!(entry.before_hit([1, 2, 2, 4], [1.0; 5]), 5.0);
        assert_eq!(entry.before_hit([1, 2, 2, 0], [1.0; 5]), 1.0);
        let len = entry.save() as u32 as usize;
        assert_eq!(len, "Object(5) OnUse 7 Object(6)\né false".len());
        // A game that is on is a new one when it is given back what it saved.
        entry::fill(b"saved");
        entry.load(5);
        assert_eq!(entry.save() as u32 as usize, "saved".len());
    }

    #[test]
    fn without_fio_everything_is_no() {
        let fio = Fio(());
        assert!(
            fio.find("").is_empty()
                && fio.position(Object(1)).is_none()
                && fio.name(Object(1)).is_none()
        );
        let mut places = Vec::new();
        fio.positions(&[Object(1)], &mut places);
        assert_eq!(places, [None]);
        let mut found = vec![Near::default()];
        assert!(!fio.near(&[], &[], 1.0, 1, &mut found) && found.is_empty());
        assert!(fio.data_names().is_empty() && fio.data("a").is_none());
        assert!(!fio.command("god") && fio.ray([0.0; 3], [1.0; 3], Object::NONE).is_none());
    }
}
