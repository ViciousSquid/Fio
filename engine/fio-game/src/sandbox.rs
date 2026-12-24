//! The sandbox a game's code runs in: a WebAssembly module, interpreted by
//! `wasmi`, that can reach its own memory and the calls below, and nothing
//! else.
//!
//! # What a module is
//!
//! Plain WebAssembly 1.0 with sign extension, saturating conversions, bulk
//! memory and mutable globals: what `rustc --target wasm32-unknown-unknown`
//! makes. No SIMD, threads, 64-bit or second memories, reference types, tail
//! calls, exceptions, or start section. It exports its memory as `memory`,
//! and of these the ones it wants:
//!
//! | export | type | |
//! |---|---|---|
//! | `fio_api` | `() -> i32` | must be there: [`API_VERSION`] |
//! | `fio_alloc` | `(len) -> ptr` | room for Fio to write `len` bytes, to be left alone until the call it was asked for returns; needed by all that are given a pointer |
//! | `fio_start` | `()` | |
//! | `fio_tick` | `(dt: f64)` | |
//! | `fio_event` | `(kind, who, by, text, name_len, value_len)` | see below |
//! | `fio_before_hit` | `(victim, attacker, kind, weapon, weapon_len, damage: f64, health: f64, x: f64, y: f64, z: f64) -> f64` | the damage to do; `kind` counts from 1 in [`HIT_KINDS`], 0 for one not there |
//! | `fio_save` | `() -> i64` | `ptr << 32 \| len` of what to keep, up to 16 MB, 0 for nothing; it is copied from there as the call returns |
//! | `fio_load` | `(ptr, len)` | |
//! | `fio_help` | `(ptr, len) -> i64` | in a helper: a job, answered as `fio_save` answers |
//! | `fio_helped` | `(helper, ptr, len)` | an answer of a helper's, before the next `fio_tick` |
//!
//! An event's `kind` is 1 for an output (`who` its source, `by` the
//! activator, then the output's name and the value, one after the other at
//! `text`), 2 for a key down and 3 for a key up (`who` the player, the key's
//! name at `text`).
//!
//! # Objects
//!
//! An object crosses as a small number, its handle, that stands for its UUID
//! (or a player's word): 0 is nobody. The UUID is the authority: a handle is
//! only looked up here and the UUID given to the [`Host`]. A handle lasts as
//! long as the sandbox does, and means nothing in a saved game, which has to
//! keep UUIDs (`name`, and `object` to turn one back).
//!
//! # What a module may import
//!
//! From the module `fio`, and no other. Everything is an `i32` if not said
//! otherwise; numbers in memory are little-endian; text is UTF-8, given as a
//! pointer and a length.
//!
//! | import | answer |
//! |---|---|
//! | `find(kind, kind_len, out, room)` | how many; handles, 4 bytes each |
//! | `position(who, out)` | 1 and three `f64`, or 0 |
//! | `positions(whos, count, out)` | how many are there; three `f64` for each handle, NaN for one that is not |
//! | `property(who, key, key_len, out, room)` | the text's length, or -1 |
//! | `set_property(who, key, key_len, value, value_len)` | 1 or 0 |
//! | `value(who, key, key_len, out, room)` | the text's length, or -1 |
//! | `input(who, input, input_len, parameter, parameter_len)` | 1 or 0 |
//! | `command(line, len)` | 1 or 0 |
//! | `walk(who, x: f64, z: f64, speed: f64)` | 1 or 0 |
//! | `ray(line, ignore, out)` | `line` is six `f64`, from and to; 1 and `x y z distance` as `f64` and what was hit as a handle (36 bytes), or 0 |
//! | `near(from, from_count, to, to_count, radius: f64, most, sight, out, room)` | how many pairs; for each the places in `from` and in `to`, and the distance as an `f32` (12 bytes): for each of `from` those of `to` within `radius`, nearest first; with `sight` not 0, only those it could see, whichever way it faces. -1 past [`limits::NEAR`], [`limits::NEAR_MOST`] or [`limits::NEAR_LINES`], or for a radius that is none |
//! | `listen(who, output, output_len)` | 1, or 0 past [`limits::LISTENS`] |
//! | `log(line, len)` | 1, or 0 past [`limits::LOG_LINES`] |
//! | `random() -> f64`, `time() -> f64` | |
//! | `object(name, len)` | the handle of a UUID or a player's word |
//! | `name(who, out, room)` | the length of its UUID or word, or -1 |
//! | `answer(out, room)` | the last answer that had no room |
//! | `data_names(offset, out, room)` | how many bytes were written, of the names of the game's data files, each ended by a 0, from byte `offset` of them on |
//! | `data_size(name, len)` | a data file's bytes, or -1 |
//! | `data_read(name, len, offset, out, room)` | how many bytes of it were written, from `offset` on: 0 past its end; or -1 |
//!
//! An answer longer than its `room` is not written: the length is given, and
//! `answer` then gives it. During `fio_before_hit`, `fio_save` and `fio_api`
//! there is no world to ask: every call that needs it answers -2 (`random`
//! and `time` -1) and does nothing.
//!
//! A pointer outside the module's memory stops the code. Anything else that
//! cannot be done (an unknown handle, text too long or not UTF-8, a number
//! that is not finite) is a plain "no".
//!
//! # Data files
//!
//! The names are those of [`Files::names`], and only a name that is exactly
//! one of them is ever looked for. Reading is quickest file by file: only the
//! last one read is held, and going back to another is charged as the first
//! time.
//!
//! # Helpers
//!
//! `helpers(n)`, once, in `fio_start` or `fio_load`, has up to
//! [`limits::HELPERS`] more instances of the module started, each with a
//! memory of its own; 1, or 0 when it cannot be. `give(helper, ptr, len)` is
//! a job for the one of that number, from 0: 1, or 0 for no such helper, in
//! `fio_load`, or past [`limits::HELPER_BYTES`] or [`limits::MESSAGES`]. The
//! jobs given up to the end of a tick are done after it, on other cores, and
//! the answers given at the start of the next, by helper and then by job,
//! however long they took. Every call to Fio made in a helper answers as in
//! `fio_save`, and so do `object`, `name` and `answer` there. If a helper
//! fails, all the game's code stops.
//!
//! # What stops it
//!
//! Going over a limit of [`limits`], a bad pointer, or a trap of its own. The
//! module and its memory are then dropped, [`Game::running`] is false for
//! good, and [`Game::take_fault`] says why.

mod calls;
mod gate;
mod helpers;
pub mod limits;
#[cfg(test)]
mod tests;

use crate::{Event, Files, Game, Hit, Host, API_VERSION};
use calls::{Data, State};
use helpers::{Helpers, Pending};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wasmi::errors::ErrorKind;
use wasmi::{
    CompilationMode, Config, CustomFuelCosts, EnforcedLimits, Engine, Error, Linker, Memory,
    Module, Store, TrapCode, TypedFunc,
};

/// The kinds of [`Hit`], by the numbers a module has them by, from 1.
pub const HIT_KINDS: [&str; 10] = [
    "bullet",
    "melee",
    "projectile",
    "explosion",
    "impact",
    "fall",
    "crush",
    "trigger",
    "fluid",
    "command",
];

type EventArgs = (i32, i32, i32, i32, i32, i32);
type HitArgs = (i32, i32, i32, i32, i32, f64, f64, f64, f64, f64);

/// A module's exports, of the right types.
struct Exports {
    memory: Memory,
    alloc: Option<TypedFunc<i32, i32>>,
    start: Option<TypedFunc<(), ()>>,
    tick: Option<TypedFunc<f64, ()>>,
    event: Option<TypedFunc<EventArgs, ()>>,
    before_hit: Option<TypedFunc<HitArgs, f64>>,
    save: Option<TypedFunc<(), i64>>,
    load: Option<TypedFunc<(i32, i32), ()>>,
    help: Option<TypedFunc<(i32, i32), i64>>,
    helped: Option<TypedFunc<(i32, i32, i32), ()>>,
}

/// One running module.
struct Machine {
    store: Store<State>,
    exports: Exports,
}

/// A game's code in its sandbox.
pub struct Sandbox {
    /// What is compiled: never changed, and shared by every [`Sandbox::fresh`].
    module: Module,
    /// The game's data files, of which nothing changes either.
    data: Option<Arc<Data>>,
    /// `None` once stopped.
    machine: Option<Machine>,
    /// `None` but for a game that has asked for some.
    helpers: Option<Box<Helpers>>,
    /// How many cores to think there are; 0 for what the machine says.
    cores: usize,
    minds_hits: bool,
    /// Fuel left until the tick is over.
    left: u64,
    /// How long it has run since the last tick, and how much too long over
    /// the ticks before ([`limits::SLOW_TICK`]).
    ran: Duration,
    slow: Duration,
    fault: Option<String>,
}

const TOO_SLOW: &str = "it kept Fio waiting too long";

fn engine() -> Engine {
    let mut config = Config::default();
    config
        .consume_fuel(true)
        // Compiled all at once: a call then costs the same fuel each time.
        .compilation_mode(CompilationMode::Eager)
        .ignore_custom_sections(true)
        .allow_start_fn(false)
        // (Every one of the interpreter's own set, `strict`, is the gate's to
        // hold, by `limits`: that set cannot be changed, and allows no more
        // than 10,000 functions whatever ours says.)
        .enforced_limits(EnforcedLimits::default())
        .fuel_cost(CustomFuelCosts {
            bytes_copied_per_fuel: limits::BYTES_COPIED_A_FUEL,
            fuel_per_bytes_translated: 0,
            fuel_per_bytes_validated: 0,
        })
        .wasm_multi_value(false)
        .wasm_multi_memory(false)
        .wasm_tail_call(false)
        .wasm_extended_const(false)
        .wasm_custom_page_sizes(false)
        .wasm_wide_arithmetic(false)
        // Only for the long form of a table's index, which today's compilers
        // write; the gate refuses the rest of that proposal.
        .wasm_reference_types(true);
    config.set_max_recursion_depth(limits::CALL_DEPTH);
    config.set_max_stack_height(limits::STACK_BYTES);
    Engine::new(&config)
}

/// Run `f`, with a panic (which would be a fault of the interpreter, met by
/// a module made to find it) as an error instead. This holds for compiling
/// and setting up; while a module runs, on some machines (x86-64) such a
/// panic ends the program before it gets here.
fn guarded<R>(f: impl FnOnce() -> Result<R, String>) -> Result<R, String> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err("it broke the interpreter".to_owned()))
}

impl Sandbox {
    /// Check, compile and set up a module; nothing of it runs but `fio_api`.
    pub fn new(wasm: &[u8]) -> Result<Self, String> {
        guarded(|| {
            gate::check(wasm)?;
            let module = Module::new(&engine(), wasm)
                .map_err(|e| format!("the code cannot be used: {e}"))?;
            Self::from_module(module)
        })
    }

    /// The same code, compiled once, from its beginning: a memory of its own,
    /// not started, sharing nothing that changes with this one, and with the
    /// same data files. It may be asked of a sandbox that has stopped.
    pub fn fresh(&self) -> Result<Self, String> {
        let made = guarded(|| Self::from_module(self.module.clone()))?;
        Ok(made.with_data(self.data.clone()))
    }

    /// Let the code read `files`, its game's own. Without this it has none.
    pub fn with_files(self, files: Arc<dyn Files>) -> Self {
        self.with_data(Some(Arc::new(Data::new(files))))
    }

    fn with_data(mut self, data: Option<Arc<Data>>) -> Self {
        if let Some(machine) = &mut self.machine {
            machine.store.data_mut().data = data.clone();
        }
        self.data = data;
        self
    }

    fn from_module(module: Module) -> Result<Self, String> {
        let machine = Machine::new(&module, limits::MEMORY_BYTES)?;
        let minds_hits = machine.exports.before_hit.is_some();
        Ok(Self {
            module,
            data: None,
            machine: Some(machine),
            helpers: None,
            cores: 0,
            minds_hits,
            left: limits::FUEL_TICK,
            ran: Duration::ZERO,
            slow: Duration::ZERO,
            fault: None,
        })
    }

    /// The tick is over: a new one's budget.
    fn refill(&mut self) {
        self.left = limits::FUEL_TICK;
        let ran = std::mem::take(&mut self.ran);
        self.slow = (self.slow + ran).saturating_sub(limits::SLOW_TICK);
        // (One that has stopped already has said why.)
        if self.slow > limits::LONGEST && self.running() {
            self.stop("tick", TOO_SLOW);
        }
        if let Some(machine) = &mut self.machine {
            let state = machine.store.data_mut();
            state.new_tick();
            if let Some(helpers) = &mut self.helpers {
                helpers.send(std::mem::take(&mut state.jobs));
            }
        }
    }

    /// Before start and load, which may start helpers: none of before.
    fn may_start(&mut self, loading: bool) {
        self.helpers = None;
        if let Some(machine) = &mut self.machine {
            let state = machine.store.data_mut();
            state.may_start = state.can_help;
            state.loading = loading;
            state.helpers = None;
            state.jobs = Vec::new();
        }
    }

    /// After them: the helpers asked for.
    fn start_helpers(&mut self) {
        let Some(machine) = &mut self.machine else {
            return;
        };
        let state = machine.store.data_mut();
        state.may_start = false;
        state.loading = false;
        let Some(count) = state.helpers.filter(|n| *n > 0) else {
            return;
        };
        let cores = match self.cores {
            0 => helpers::cores(),
            cores => cores,
        };
        match Helpers::start(&self.module, count, cores) {
            Ok(helpers) => self.helpers = Some(Box::new(helpers)),
            Err((what, why)) => self.stop(&what, &why),
        }
    }

    /// What a saved game had waiting, for the same helpers.
    fn go_on(&mut self, pending: Pending, host: &mut dyn Host) {
        if pending.answers.is_empty() && pending.jobs.is_empty() {
            return;
        }
        let (Some(machine), helpers) = (&mut self.machine, &mut self.helpers) else {
            return;
        };
        match helpers.as_mut().filter(|h| h.count() == usize::from(pending.count)) {
            Some(helpers) => {
                helpers.give_back(pending.answers);
                machine.store.data_mut().jobs = pending.jobs;
            }
            None => host.log(
                "(The saved game had other helpers than the game has now: what they were at is lost.)",
            ),
        }
    }

    /// Wait for the helpers that are at work.
    fn wait(&mut self) {
        let Some(helpers) = &mut self.helpers else {
            return;
        };
        let began = Instant::now();
        let waited = helpers.wait();
        // Fio is held up by them no less than by the game itself.
        self.ran += began.elapsed();
        if let Err((what, why)) = waited {
            self.stop(&what, &why);
        }
    }

    /// Call the module with at most `fuel`, and stop it for good on a fault.
    /// Without a `host`, what needs one answers "not now".
    fn run<R>(
        &mut self,
        what: &str,
        fuel: u64,
        host: Option<&mut dyn Host>,
        f: impl FnOnce(&mut Machine) -> Result<R, Error>,
    ) -> Option<R> {
        let mut machine = self.machine.take()?;
        let once = matches!(what, "start" | "load");
        let longest = if once {
            limits::LONGEST_START
        } else {
            limits::LONGEST
        };
        machine.store.data_mut().begin(host.is_some(), longest);
        let began = Instant::now();
        let result = catch_unwind(AssertUnwindSafe(|| {
            machine.store.set_fuel(fuel)?;
            match host {
                Some(host) => calls::lend(host, || f(&mut machine)),
                None => f(&mut machine),
            }
        }));
        if !once {
            self.ran += began.elapsed();
        }
        let why = match result {
            Ok(Ok(answer)) => {
                self.machine = Some(machine);
                return Some(answer);
            }
            Ok(Err(error)) => match machine.store.data_mut().take_panic() {
                // Fio's own fault, met while it answered: not the game's.
                Some(panic) => resume_unwind(panic),
                None => reason(&error),
            },
            Err(_) => "it broke the interpreter".to_owned(),
        };
        self.machine = Some(machine);
        self.stop(what, &why);
        None
    }

    /// Stop it for good.
    fn stop(&mut self, what: &str, why: &str) {
        self.fault = Some(format!("The game's code was stopped in its {what}: {why}."));
        // Its memory is freed. (Guarded, since a panic may have left it in
        // any state.)
        let of_it = (self.machine.take(), self.helpers.take());
        let _ = catch_unwind(AssertUnwindSafe(|| drop(of_it)));
    }

    /// [`Sandbox::run`] on what is left of the tick's fuel.
    fn run_in_tick<R>(
        &mut self,
        what: &str,
        most: u64,
        host: Option<&mut dyn Host>,
        f: impl FnOnce(&mut Machine) -> Result<R, Error>,
    ) -> Option<R> {
        let fuel = most.min(self.left);
        let answer = self.run(what, fuel, host, f)?;
        let unused = self
            .machine
            .as_ref()
            .and_then(|m| m.store.get_fuel().ok())
            .unwrap_or(0);
        self.left -= fuel.saturating_sub(unused);
        Some(answer)
    }
}

/// Why a call failed, for a person.
fn reason(error: &Error) -> String {
    if let ErrorKind::Message(text) = error.kind() {
        return text.to_string();
    }
    match error.as_trap_code() {
        Some(TrapCode::OutOfFuel) => "it did more work than it may",
        Some(TrapCode::UnreachableCodeReached) => "it gave up (a panic, or an `unreachable`)",
        Some(TrapCode::MemoryOutOfBounds) => "it used memory it does not have",
        Some(TrapCode::StackOverflow) => "its functions called each other too deep",
        Some(TrapCode::IntegerDivisionByZero) => "it divided by zero",
        Some(TrapCode::IntegerOverflow | TrapCode::BadConversionToInteger) => {
            "a number did not fit"
        }
        Some(
            TrapCode::TableOutOfBounds | TrapCode::IndirectCallToNull | TrapCode::BadSignature,
        ) => "it called a function that is not there",
        _ => return error.to_string(),
    }
    .to_owned()
}

impl Machine {
    /// An instance of `module` that may have `memory` bytes, with only its
    /// `fio_api` run.
    fn new(module: &Module, memory: usize) -> Result<Self, String> {
        let engine = module.engine();
        let mut linker = Linker::new(engine);
        calls::define(&mut linker).map_err(|e| e.to_string())?;
        let mut store = Store::new(engine, State::new(memory));
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(limits::FUEL_SETUP)
            .map_err(|e| e.to_string())?;
        let instance = linker
            .instantiate_and_start(&mut store, module)
            .map_err(|e| format!("the code cannot be set up: {e}"))?;

        macro_rules! export {
            ($name:literal) => {
                match instance.get_export(&store, $name) {
                    None => None,
                    Some(_) => Some(instance.get_typed_func(&store, $name).map_err(|_| {
                        format!("the code's `{}` is not a function of the right type", $name)
                    })?),
                }
            };
        }
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or("the code does not export its `memory`")?;
        let api: Option<TypedFunc<(), i32>> = export!("fio_api");
        let exports = Exports {
            memory,
            alloc: export!("fio_alloc"),
            start: export!("fio_start"),
            tick: export!("fio_tick"),
            event: export!("fio_event"),
            before_hit: export!("fio_before_hit"),
            save: export!("fio_save"),
            load: export!("fio_load"),
            help: export!("fio_help"),
            helped: export!("fio_helped"),
        };
        if exports.alloc.is_none()
            && (exports.event.is_some()
                || exports.before_hit.is_some()
                || exports.load.is_some()
                || exports.help.is_some()
                || exports.helped.is_some())
        {
            return Err("the code has to export `fio_alloc` as well".to_owned());
        }
        store.data_mut().memory = Some(memory);
        let version = api
            .ok_or("the code does not export `fio_api`, so it is not a game for Fio")?
            .call(&mut store, ())
            .map_err(|e| format!("the code's `fio_api` failed: {}", reason(&e)))?;
        if version != API_VERSION as i32 {
            return Err(format!(
                "the code is for version {version} of Fio's game calls; this Fio has {API_VERSION}"
            ));
        }
        let left = store.get_fuel().unwrap_or(0);
        let can_help = exports.help.is_some();
        store.data_mut().can_help = can_help;
        store.data_mut().setup = limits::FUEL_SETUP.saturating_sub(left);
        Ok(Self { store, exports })
    }

    /// What `ptr << 32 | len` stands for.
    fn packed(&self, packed: i64) -> Result<&[u8], Error> {
        let (at, len) = ((packed >> 32) as i32, packed as i32);
        if len == 0 {
            return Ok(&[]);
        }
        calls::slice(self.exports.memory.data(&self.store), at, len)
    }

    /// Have the module make room for `parts` and write them there, one after
    /// the other. No bytes need no room.
    fn put(&mut self, parts: &[&[u8]]) -> Result<i32, Error> {
        let len = parts.iter().map(|p| p.len()).sum::<usize>();
        if len == 0 {
            return Ok(0);
        }
        // Each part is under a limit far below 2 GB.
        let len = i32::try_from(len).map_err(|_| Error::new("too much was to be written"))?;
        let Some(alloc) = self.exports.alloc else {
            return Err(Error::new("it has no `fio_alloc`"));
        };
        let at = alloc.call(&mut self.store, len)?;
        if at == 0 {
            return Err(Error::new("its `fio_alloc` found no room"));
        }
        let mut rest = calls::slice_mut(self.exports.memory.data_mut(&mut self.store), at, len)?;
        for part in parts {
            let (here, after) = rest.split_at_mut(part.len());
            here.copy_from_slice(part);
            rest = after;
        }
        Ok(at)
    }
}

/// The most of `text` that may cross.
fn cut(text: &str) -> &str {
    let mut end = text.len().min(limits::TEXT_OUT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A number for the module: 0 for one that is not finite.
fn finite(number: f64) -> f64 {
    if number.is_finite() {
        number
    } else {
        0.0
    }
}

impl Game for Sandbox {
    fn start(&mut self, host: &mut dyn Host) {
        self.may_start(false);
        self.run("start", limits::FUEL_START, Some(host), |m| {
            match m.exports.start {
                Some(start) => start.call(&mut m.store, ()),
                None => Ok(()),
            }
        });
        self.start_helpers();
        self.refill();
    }

    fn tick(&mut self, host: &mut dyn Host, dt: f64) {
        self.wait();
        let answers = match &mut self.helpers {
            Some(helpers) => helpers.take_answers(),
            None => Vec::new(),
        };
        self.run_in_tick("tick", limits::FUEL_TICK, Some(host), |m| {
            for answer in &answers {
                let Some(helped) = m.exports.helped else {
                    break;
                };
                let at = m.put(&[&answer.bytes])?;
                let len = answer.bytes.len() as i32;
                helped.call(&mut m.store, (answer.helper as i32, at, len))?;
            }
            match m.exports.tick {
                Some(tick) => tick.call(&mut m.store, finite(dt)),
                None => Ok(()),
            }
        });
        self.refill();
    }

    fn event(&mut self, host: &mut dyn Host, event: &Event) {
        self.run_in_tick("events", limits::FUEL_EVENT, Some(host), |m| {
            let Some(call) = m.exports.event else {
                return Ok(());
            };
            let (kind, who, by, name, value) = match event {
                Event::Output {
                    source,
                    output,
                    value,
                    activator,
                } => (1, source, activator.as_str(), output, value.as_str()),
                Event::Key { player, key, down } => {
                    (if *down { 2 } else { 3 }, player, "", key, "")
                }
            };
            let (name, value) = (cut(name), cut(value));
            let state = m.store.data_mut();
            let (who, by) = (state.handle(who)?, state.handle(by)?);
            let at = m.put(&[name.as_bytes(), value.as_bytes()])?;
            call.call(
                &mut m.store,
                (kind, who, by, at, name.len() as i32, value.len() as i32),
            )
        });
    }

    fn before_hit(&mut self, hit: &Hit) -> f64 {
        if !self.minds_hits() {
            return hit.damage;
        }
        let damage = self.run_in_tick("answer to a hit", limits::FUEL_HIT, None, |m| {
            let Some(call) = m.exports.before_hit else {
                return Ok(hit.damage);
            };
            let state = m.store.data_mut();
            let (victim, attacker) = (state.handle(&hit.victim)?, state.handle(&hit.attacker)?);
            let kind = HIT_KINDS
                .iter()
                .position(|k| *k == hit.kind)
                .map_or(0, |i| i as i32 + 1);
            let weapon = cut(&hit.weapon);
            let at = m.put(&[weapon.as_bytes()])?;
            let [x, y, z] = hit.from.map(finite);
            let (damage, health) = (finite(hit.damage), finite(hit.health));
            let len = weapon.len() as i32;
            call.call(
                &mut m.store,
                (victim, attacker, kind, at, len, damage, health, x, y, z),
            )
        });
        match damage {
            Some(damage) if damage.is_finite() => damage.clamp(-limits::NUMBER, limits::NUMBER),
            _ => hit.damage,
        }
    }

    fn minds_hits(&self) -> bool {
        self.minds_hits && self.running()
    }

    fn save(&mut self) -> Vec<u8> {
        // What they are at work on is kept as answered.
        self.wait();
        let mut kept = self.run("save", limits::FUEL_SAVE, None, |m| {
            let Some(save) = m.exports.save else {
                return Ok(Vec::new());
            };
            let packed = save.call(&mut m.store, ())?;
            let state = m.packed(packed)?;
            if state.len() > limits::STATE_BYTES {
                return Err(Error::new(format!(
                    "what it would keep is over {} bytes",
                    limits::STATE_BYTES
                )));
            }
            Ok(state.to_vec())
        });
        if let (Some(kept), Some(machine)) = (&mut kept, &self.machine) {
            let (count, answers) = match &self.helpers {
                Some(helpers) => (helpers.count(), helpers.answers()),
                None => (0, Vec::new()),
            };
            Pending::write(count, &answers, &machine.store.data().jobs, kept);
        }
        kept.unwrap_or_default()
    }

    fn load(&mut self, host: &mut dyn Host, state: &[u8]) {
        if !self.running() {
            return;
        }
        let (state, pending) = match Pending::read(state) {
            Ok(read) => read,
            Err(why) => return self.stop("load", &why),
        };
        self.may_start(true);
        self.run("load", limits::FUEL_START, Some(&mut *host), |m| {
            let Some(load) = m.exports.load else {
                return Ok(());
            };
            if state.len() > limits::STATE_BYTES {
                return Err(Error::new(format!(
                    "what was kept is over {} bytes",
                    limits::STATE_BYTES
                )));
            }
            // A new world may have forgotten what was listened to.
            m.store.data_mut().forget_listens();
            let at = m.put(&[state])?;
            load.call(&mut m.store, (at, state.len() as i32))
        });
        self.start_helpers();
        self.refill();
        self.go_on(pending, host);
    }

    fn take_fault(&mut self) -> Option<String> {
        self.fault.take()
    }

    fn running(&self) -> bool {
        self.machine.is_some()
    }
}
