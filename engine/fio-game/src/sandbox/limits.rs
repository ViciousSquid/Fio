//! How much a game's code may have and do. One unit of fuel is one
//! WebAssembly instruction, 2 to 4 ns on a desktop (the `measure` test), and
//! up to 20 ns for the slowest that can be found: reads all over its memory.
//! A call to Fio is charged what it costs Fio, by the same measure.
//!
//! A module at all of these at once has Fio hold under 500 MB, its own 64 MB
//! and the 280 MB of the worst code there is among them
//! (`measure_one_at_every_limit`). Each helper it starts may add its 32 MB:
//! under 800 MB with all 8.

use std::time::Duration;

/// A module's bytes: what a big Rust game is, several times over. Compiling
/// is done for the whole module at once, so this bounds that too.
pub const MODULE_BYTES: usize = 12 << 20;
/// Bytes of functions among them, which is what takes time to compile: as
/// many as fit (owner, 2026-12-23: 12 MB).
pub const CODE_BYTES: usize = 12 << 20;
/// Functions, imports, and the other lists of a module. Each is held in
/// tables by the interpreter, so a list must not be long for few bytes. The
/// slowest module found within all of these takes 1 to 1.5 s and 280 MB,
/// ordinary code of the full size 0.6 to 0.9 s and 50 MB (`measure_compiling`).
pub const FUNCTIONS: u32 = 60_000;
pub const TYPES: u32 = 2_000;
pub const IMPORTS: u32 = 64;
pub const GLOBALS: u32 = 1_000;
pub const EXPORTS: u32 = 1_000;
pub const SEGMENTS: u32 = 1_000;
/// Parameters of a function: they are copied at each call.
pub const PARAMETERS: usize = 32;
/// Local variables of a function, blocks inside each other, and values on
/// its stack at once: the compiler does work for each of these at every
/// block, so their product is what a module could make it slow with.
pub const LOCALS: u32 = 10_000;
/// The variables of all functions together: each costs the compiler some 5 ns,
/// and can be asked for by the thousand in 4 bytes.
pub const ALL_LOCALS: u64 = 20_000_000;
pub const BLOCK_DEPTH: u32 = 2_000;
pub const VALUES: u32 = 500;

/// Its memory, of which there is one: 64 MB. Asking for more fails as it does
/// on a full machine, which in Rust is a panic. (While it grows, up to twice
/// that may be set aside for it.)
pub const MEMORY_BYTES: usize = 64 << 20;
/// Its one table (of functions to call by number): as many as there may be
/// functions in a large game, for 1 MB at most, filled in 0.6 ms.
pub const TABLE_ITEMS: usize = 60_000;

/// Functions inside each other, and the bytes of all their variables. The
/// interpreter keeps these on the heap: Fio's own stack does not grow.
pub const CALL_DEPTH: usize = 1_000;
pub const STACK_BYTES: usize = 1 << 20;

/// Fuel for a tick: 40 to 80 ms, and 0.4 s at the very worst, so far more
/// than a tick at 60 Hz has: it is what stops a game that hangs, not what
/// keeps one fast. All the calls of one tick share it, so a thousand events
/// cannot cost a thousand budgets.
pub const FUEL_TICK: u64 = 20_000_000;
/// The most of it that one event, or one answer to a hit, may take.
pub const FUEL_EVENT: u64 = 5_000_000;
pub const FUEL_HIT: u64 = 1_000_000;
/// Start and load: once, while a person is waiting for the world anyway.
pub const FUEL_START: u64 = 300_000_000;
/// Saving: enough to write all of [`STATE_BYTES`] from its parts.
pub const FUEL_SAVE: u64 = 300_000_000;
/// Setting up, which is copying its data in and asking its version.
pub const FUEL_SETUP: u64 = 10_000_000;
/// Copying is charged by the byte (`memory.fill` and the like).
pub const BYTES_COPIED_A_FUEL: u32 = 16;

/// What a game may have Fio remember between plays, in bytes of text.
pub const REMEMBERED: usize = 256 << 10;

/// What each call to Fio is charged, before what it brings back.
pub mod cost {
    /// Handles, `random`, `time`.
    pub const SMALL: u64 = 100;
    pub const POSITION: u64 = 100;
    pub const PROPERTY: u64 = 500;
    pub const SET_PROPERTY: u64 = 1_000;
    pub const INPUT: u64 = 2_000;
    pub const LOG: u64 = 1_000;
    pub const LISTEN: u64 = 1_000;
    pub const VALUE: u64 = 1_000;
    /// These look at every object of the world, or at its walls.
    pub const FIND: u64 = 10_000;
    /// `nearest:` looks at every object; the other live values at a few.
    pub const NEAREST: u64 = 50_000;
    pub const WALK: u64 = 5_000;
    pub const RAY: u64 = 5_000;
    pub const COMMAND: u64 = 20_000;
    /// Reading a data file, unless it is the last one read; and how many of
    /// its bytes, all of them, a unit of fuel is for. (To unpack one takes
    /// some 1 to 3 ns a byte.)
    pub const DATA_OPEN: u64 = 20_000;
    pub const DATA_BYTES: u64 = 2;
    /// `near`: for each name looked up, each pair measured, each line of
    /// sight drawn, and each one found.
    pub const NEAR_NAME: u64 = 30;
    pub const NEAR_PAIR: u64 = 2;
    pub const NEAR_LINE: u64 = 300;
    pub const NEAR_FOUND: u64 = 10;
    /// Starting a helper, beside what setting up the module takes.
    pub const HELPER: u64 = 100_000;
    /// For each object found, before the list of them is made.
    pub const FOUND: u64 = 50;
    /// A ray, for each unit of its length.
    pub const RAY_UNIT: u64 = 1;
}

/// Time by the clock. Fuel bounds what the code does itself; a call that
/// looks through the world costs Fio more the bigger the world is, and a
/// game that asks for the most of them at every tick would hold Fio, and the
/// user's Stop, for ever. One call into the code may last this long:
pub const LONGEST: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// and start and load this long, while a person waits for a world anyway.
pub const LONGEST_START: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 60 });
/// A tick with its events that takes longer than this is slow (nobody plays
/// at four ticks a second), and the time over it is counted until there is
/// [`LONGEST`] of it. A tick that is not slow takes as much off the count,
/// so a machine that was busy for a while ends no game.
pub const SLOW_TICK: Duration = Duration::from_millis(250);

/// Calls to Fio between two ticks. Fuel stops a flood first; this is for the
/// cheapest ones.
pub const HOST_CALLS: u32 = 50_000;
/// Console lines between two ticks: more are dropped, and that is said.
pub const LOG_LINES: u32 = 100;
/// Outputs listened to, each of them looked at for every output that fires.
pub const LISTENS: usize = 1_000;

/// Text from the module: a console line, a property's value.
pub const TEXT_IN: usize = 4_096;
/// The name of a property, an input, an output or a type; and an object's.
pub const NAME: usize = 256;
/// Text to the module; longer is cut.
pub const TEXT_OUT: usize = 65_536;
/// Objects `find` brings back, and that `positions` takes at once.
pub const FOUND: usize = 100_000;
/// Objects in each list of `near`, and the most it finds for one of them.
pub const NEAR: usize = 4_096;
pub const NEAR_MOST: u32 = 64;
/// The most fuel's worth that Fio is asked for at once by `near`, if every
/// pair were measured and every line drawn: more is asked in parts, each paid
/// for before the next, so that none takes over some 20 ms on one core.
pub const NEAR_RUN: u64 = 6_000_000;
/// The lines, as [`crate::NearAnswer`] counts them, that one object may need:
/// how many are looked for, times 1 and the thousands of units of the radius.
/// It cannot be asked in parts, so more is refused.
pub const NEAR_LINES: u64 = 40_000;

/// Objects it has handles of, over its whole life: some 20 MB of ours when
/// they are UUIDs, 70 MB for the longest names there may be.
pub const HANDLES: usize = 200_000;
/// Bytes of properties it has written, since the world has to hold them.
pub const WRITTEN: usize = 32 << 20;

/// A game's own data files ([`crate::Files`]), and the bytes of one: the last
/// one read is held, so that it can be read in parts.
pub const DATA_FILES: usize = 10_000;
pub const DATA_FILE_BYTES: usize = 16 << 20;
/// Bytes of a data file's name.
pub const DATA_NAME: usize = 1_024;

/// Helpers a game may have, and what one of them may have of memory.
pub const HELPERS: u32 = 8;
pub const HELPER_MEMORY: usize = 32 << 20;
/// Fuel for all of a game's helpers together in a tick, shared out evenly
/// before they start: 15 to 20 ms, and 0.1 s at the very worst, which is what
/// a machine of one core waits.
pub const FUEL_HELPERS: u64 = 5_000_000;
/// The bytes of all jobs of a tick, and of all answers; and how many each.
pub const HELPER_BYTES: usize = 1 << 20;
pub const MESSAGES: usize = 1_000;

/// The most that [`crate::Game::save`] gives back: what the game keeps, and
/// what its helpers had not been given or had not given yet.
pub const SAVED_BYTES: usize = STATE_BYTES + super::helpers::PENDING_BYTES;
/// What it would have a saved game keep.
pub const STATE_BYTES: usize = 16 << 20;

/// The largest number taken as a place or a speed, or as damage: far outside
/// any world, and small enough that sums of them stay exact enough to end.
pub const NUMBER: f64 = 1_000_000.0;
