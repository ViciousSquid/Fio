//! What a module may call: the [`Host`], and the handles that stand for
//! UUIDs. Each call is charged first, its pointers are looked at next, and
//! only then is anything asked of Fio.

use super::helpers::{self, Message};
use super::limits::{self, cost};
use super::{cut, finite};
use crate::{Files, Host};
use std::any::Any;
use std::collections::{BTreeSet, HashMap};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wasmi::{Caller, Error, Linker, Memory, StoreLimits, StoreLimitsBuilder, TrapCode};

/// The one module a game's code imports from.
pub const MODULE: &str = "fio";

/// All that is in it, as [`define`] has it.
pub const NAMES: [&str; 25] = [
    "find",
    "position",
    "positions",
    "property",
    "set_property",
    "value",
    "input",
    "command",
    "walk",
    "ray",
    "listen",
    "log",
    "random",
    "time",
    "object",
    "name",
    "answer",
    "data_names",
    "data_size",
    "data_read",
    "near",
    "helpers",
    "give",
    "remembered",
    "remember",
];

/// Answers of the calls.
const YES: i32 = 1;
const NO: i32 = 0;
const NONE: i32 = -1;
const NOT_NOW: i32 = -2;

// The Host is lent for the length of one call: `with` finds it only inside
// `using`, on the same thread.
environmental::environmental!(lent: trait Host);

/// Run `f`, whose calls to Fio go to `host`.
pub fn lend<R>(host: &mut dyn Host, f: impl FnOnce() -> R) -> R {
    lent::using(host, f)
}

/// A game's data files, by the names it may ask for.
pub struct Data {
    files: Arc<dyn Files>,
    names: BTreeSet<String>,
    /// The names in order, each ended by a 0.
    list: Vec<u8>,
}

impl Data {
    pub fn new(files: Arc<dyn Files>) -> Self {
        let names = files.names().iter().take(limits::DATA_FILES);
        let names: BTreeSet<String> = names
            .filter(|n| n.len() <= limits::DATA_NAME && !n.contains('\0'))
            .cloned()
            .collect();
        let list = names.iter().flat_map(|n| n.bytes().chain([0])).collect();
        Self { files, names, list }
    }
}

/// What is kept beside a running module.
pub struct State {
    pub limits: StoreLimits,
    pub memory: Option<Memory>,
    /// Whether this call has a [`Host`].
    here: bool,
    /// A panic of the [`Host`]'s, to go on once the interpreter is left.
    panic: Option<Box<dyn Any + Send>>,
    /// Handle `n` is `names[n - 1]`.
    names: Vec<Arc<str>>,
    handles: HashMap<Arc<str>, i32>,
    pub data: Option<Arc<Data>>,
    /// The data file last read, and its name.
    held: Option<(String, Arc<[u8]>)>,
    /// Data files that are in the list and could not be read.
    gone: BTreeSet<String>,
    /// The last answer that had no room.
    answer: Vec<u8>,
    listens: BTreeSet<(i32, String)>,
    /// The properties written, by object and key, with their sizes, and the
    /// sum of those.
    written: HashMap<(i32, String), usize>,
    written_bytes: usize,
    /// Since the last tick.
    calls: u32,
    lines: u32,
    /// Whether this is a helper's, which has nobody to ask, ever.
    pub helper: bool,
    /// Whether the module may start helpers now; what one takes to set up;
    /// and how many it has asked for.
    pub may_start: bool,
    /// Whether this is a load, in which no jobs are taken: those of the saved
    /// game come first.
    pub loading: bool,
    /// Whether it has a `fio_help`.
    pub can_help: bool,
    pub setup: u64,
    pub helpers: Option<u32>,
    /// The jobs for them since the last tick.
    pub jobs: Vec<Message>,
    /// When the call into the module that is running has lasted too long.
    until: Instant,
}

impl State {
    /// For a module that may have `memory` bytes.
    pub fn new(memory: usize) -> Self {
        let limits = StoreLimitsBuilder::new()
            .memory_size(memory)
            .table_elements(limits::TABLE_ITEMS)
            .instances(1)
            .tables(1)
            .memories(1)
            .build();
        Self {
            limits,
            memory: None,
            here: false,
            panic: None,
            names: Vec::new(),
            handles: HashMap::new(),
            data: None,
            held: None,
            gone: BTreeSet::new(),
            answer: Vec::new(),
            listens: BTreeSet::new(),
            written: HashMap::new(),
            written_bytes: 0,
            calls: 0,
            lines: 0,
            helper: false,
            may_start: false,
            loading: false,
            can_help: false,
            setup: 0,
            helpers: None,
            jobs: Vec::new(),
            until: Instant::now() + limits::LONGEST_START,
        }
    }

    pub fn begin(&mut self, here: bool, longest: Duration) {
        self.here = here;
        self.until = Instant::now() + longest;
    }

    pub fn take_panic(&mut self) -> Option<Box<dyn Any + Send>> {
        self.panic.take()
    }

    pub fn new_tick(&mut self) {
        self.calls = 0;
        self.lines = 0;
        // Only good until the module's next look, and it may be long.
        self.answer = Vec::new();
    }

    pub fn forget_listens(&mut self) {
        self.listens.clear();
    }

    /// The handle of an object, given its first time it is named.
    pub fn handle(&mut self, name: &str) -> Result<i32, Error> {
        if name.is_empty() || name.len() > limits::NAME {
            return Ok(0);
        }
        if let Some(handle) = self.handles.get(name) {
            return Ok(*handle);
        }
        if self.names.len() >= limits::HANDLES {
            return Err(Error::new(format!(
                "it has met more than {} objects",
                limits::HANDLES
            )));
        }
        let name: Arc<str> = name.into();
        self.names.push(name.clone());
        let handle = self.names.len() as i32;
        self.handles.insert(name, handle);
        Ok(handle)
    }

    fn name(&self, handle: i32) -> Option<Arc<str>> {
        let index = usize::try_from(handle).ok()?.checked_sub(1)?;
        self.names.get(index).cloned()
    }

    /// Note a property about to be written, since the world will hold it.
    fn write(&mut self, who: i32, key: &str, value: &str) -> Result<(), Error> {
        // What a map entry and two strings take beside their text.
        let size = 100 + key.len() + value.len();
        let before = self
            .written
            .insert((who, key.to_owned()), size)
            .unwrap_or(0);
        self.written_bytes = self.written_bytes - before + size;
        if self.written_bytes > limits::WRITTEN {
            return Err(Error::new(format!(
                "the properties it has set are over {} bytes",
                limits::WRITTEN
            )));
        }
        Ok(())
    }
}

type Asker<'a> = Caller<'a, State>;

fn outside() -> Error {
    Error::new("it gave Fio an address outside its memory")
}

fn range(at: i32, len: i32) -> Option<std::ops::Range<usize>> {
    // Addresses are unsigned: a "negative" one is above 2 GB, and outside.
    let at = usize::try_from(at as u32).ok()?;
    let len = usize::try_from(len as u32).ok()?;
    Some(at..at.checked_add(len)?)
}

/// `len` bytes of a module's memory, or the fault of there being none.
pub fn slice(memory: &[u8], at: i32, len: i32) -> Result<&[u8], Error> {
    range(at, len)
        .and_then(|r| memory.get(r))
        .ok_or_else(outside)
}

pub fn slice_mut(memory: &mut [u8], at: i32, len: i32) -> Result<&mut [u8], Error> {
    range(at, len)
        .and_then(|r| memory.get_mut(r))
        .ok_or_else(outside)
}

fn memory(c: &Asker) -> Result<Memory, Error> {
    // Set before anything of the module runs.
    c.data().memory.ok_or_else(outside)
}

fn bytes<'a>(c: &'a Asker, at: i32, len: i32) -> Result<&'a [u8], Error> {
    slice(memory(c)?.data(c), at, len)
}

fn bytes_mut<'a>(c: &'a mut Asker, at: i32, len: i32) -> Result<&'a mut [u8], Error> {
    slice_mut(memory(c)?.data_mut(c), at, len)
}

/// Take `fuel` for work done outside the module.
fn spend(c: &mut Asker, fuel: u64) -> Result<(), Error> {
    let left = c.get_fuel()?.checked_sub(fuel).ok_or(TrapCode::OutOfFuel)?;
    c.set_fuel(left)
}

/// Charge for a call. False when there is no world to ask now.
fn begin(c: &mut Asker, fuel: u64) -> Result<bool, Error> {
    spend(c, fuel)?;
    let state = c.data_mut();
    state.calls += 1;
    if state.calls > limits::HOST_CALLS {
        return Err(Error::new(format!(
            "it asked Fio more than {} things in a tick",
            limits::HOST_CALLS
        )));
    }
    Ok(state.here)
}

/// Ask Fio. (`None` cannot be, after [`begin`] said there is a world.) A
/// panic there may not pass through the interpreter, which would end Fio
/// with no word: it waits in [`State`] until the interpreter has returned.
fn ask<R>(c: &mut Asker, f: impl FnOnce(&mut dyn Host) -> R) -> Result<R, Error> {
    caught(c, || lent::with(|host| f(host)))?.ok_or_else(|| Error::new("there is no world to ask"))
}

/// Run code of Fio's whose panic is to wait.
fn caught<R>(c: &mut Asker, f: impl FnOnce() -> R) -> Result<R, Error> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(_) if Instant::now() > c.data().until => Err(Error::new(super::TOO_SLOW)),
        Ok(answer) => Ok(answer),
        Err(panic) => {
            c.data_mut().panic = Some(panic);
            Err(Error::new("Fio failed while it answered"))
        }
    }
}

/// Text of the module's: `None` when it is too long, or not UTF-8.
fn text(c: &mut Asker, at: i32, len: i32, most: usize) -> Result<Option<String>, Error> {
    let bytes = bytes(c, at, len)?;
    if bytes.len() > most {
        return Ok(None);
    }
    let text = std::str::from_utf8(bytes).ok().map(str::to_owned);
    spend(c, u64::from(len as u32))?;
    Ok(text)
}

/// Give the module bytes: written when there is room, else kept for
/// `answer`. `room` is checked whether or not it is used.
fn give(c: &mut Asker, found: Vec<u8>, out: i32, room: i32) -> Result<(), Error> {
    spend(c, found.len() as u64 / 8)?;
    let place = bytes_mut(c, out, room)?;
    match place.get_mut(..found.len()) {
        Some(place) => place.copy_from_slice(&found),
        None => c.data_mut().answer = found,
    }
    Ok(())
}

fn give_text(c: &mut Asker, found: Option<String>, out: i32, room: i32) -> Result<i32, Error> {
    let Some(mut found) = found else {
        return Ok(NONE);
    };
    found.truncate(cut(&found).len());
    let len = found.len() as i32;
    give(c, found.into_bytes(), out, room)?;
    Ok(len)
}

/// The place of an object that has a sensible one.
fn place(host: &mut dyn Host, who: &str) -> Option<[f64; 3]> {
    host.position(who)
        .filter(|at| at.iter().all(|n| n.is_finite()))
}

fn put_numbers(place: &mut [u8], numbers: &[f64]) {
    for (place, number) in place.chunks_exact_mut(8).zip(numbers) {
        place.copy_from_slice(&number.to_le_bytes());
    }
}

fn sensible(number: f64) -> bool {
    number.abs() <= limits::NUMBER // false for NaN
}

/// Whether `value` is, or has among its numbers, one that is not finite: a
/// property or a parameter so written would be read as one. Whatever stands
/// between numbers (commas, spaces, brackets) is taken to.
fn unsound(value: &str) -> bool {
    let mut parts = value
        .split(|c: char| !c.is_alphanumeric() && !"+-._".contains(c))
        .filter(|p| !p.is_empty())
        .map(str::parse::<f64>);
    let mut any = false;
    parts.all(|n| {
        n.is_ok_and(|n| {
            any |= !n.is_finite();
            true
        })
    }) && any
}

fn find(mut c: Asker, kind: i32, kind_len: i32, out: i32, room: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::FIND)?;
    let kind = text(&mut c, kind, kind_len, limits::NAME)?;
    let bytes_of_room = room
        .checked_mul(4)
        .filter(|r| *r >= 0)
        .ok_or_else(outside)?;
    bytes(&c, out, bytes_of_room)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let Some(kind) = kind else { return Ok(NO) };
    // Paid for before the list is made: a game with no fuel left for it
    // makes Fio copy no name.
    let many = ask(&mut c, |host| host.count(&kind))?.min(limits::FOUND);
    spend(&mut c, many as u64 * cost::FOUND)?;
    let mut found = ask(&mut c, |host| host.find(&kind))?;
    found.truncate(many);
    let mut handles = Vec::with_capacity(found.len() * 4);
    for name in &found {
        handles.extend(c.data_mut().handle(name)?.to_le_bytes());
    }
    give(&mut c, handles, out, bytes_of_room)?;
    Ok(found.len() as i32)
}

fn position(mut c: Asker, who: i32, out: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::POSITION)?;
    bytes(&c, out, 24)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let Some(who) = c.data().name(who) else {
        return Ok(NO);
    };
    let Some(at) = ask(&mut c, |host| place(host, &who))? else {
        return Ok(NO);
    };
    put_numbers(bytes_mut(&mut c, out, 24)?, &at);
    Ok(YES)
}

fn positions(mut c: Asker, whos: i32, count: i32, out: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::POSITION)?;
    // A count past the limit is far outside any memory's use of it too.
    let count = usize::try_from(count)
        .ok()
        .filter(|n| *n <= limits::FOUND)
        .ok_or_else(outside)?;
    spend(&mut c, count as u64 * cost::POSITION)?;
    let whos = bytes(&c, whos, count as i32 * 4)?.to_vec();
    bytes(&c, out, count as i32 * 24)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let names: Vec<_> = whos
        .chunks_exact(4)
        .map(|b| c.data().name(i32::from_le_bytes([b[0], b[1], b[2], b[3]])))
        .collect();
    let places: Vec<_> = ask(&mut c, |host| {
        names
            .iter()
            .map(|who| who.as_ref().and_then(|who| place(host, who)))
            .collect()
    })?;
    let out = bytes_mut(&mut c, out, count as i32 * 24)?;
    for (out, at) in out.chunks_exact_mut(24).zip(&places) {
        // One NaN, by its bits: they are not the same on every machine.
        put_numbers(
            out,
            &at.unwrap_or([f64::from_bits(0x7ff8_0000_0000_0000); 3]),
        );
    }
    Ok(places.iter().flatten().count() as i32)
}

/// `property` and `value`: something of an object's, as text.
fn read(
    mut c: Asker,
    fuel: u64,
    [who, key, key_len, out, room]: [i32; 5],
    f: impl FnOnce(&mut dyn Host, &str, &str) -> Option<String>,
) -> Result<i32, Error> {
    let here = begin(&mut c, fuel)?;
    let key = text(&mut c, key, key_len, limits::NAME)?;
    bytes(&c, out, room)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let (Some(who), Some(key)) = (c.data().name(who), key) else {
        return Ok(NONE);
    };
    let goes_over_all = ["nearest", "busiest", "heat"];
    let word = key.to_ascii_lowercase();
    if fuel == cost::VALUE && goes_over_all.iter().any(|w| word.contains(w)) {
        spend(&mut c, cost::NEAREST)?;
    }
    let found = ask(&mut c, |host| f(host, &who, &key))?;
    give_text(&mut c, found, out, room)
}

fn property(c: Asker, who: i32, key: i32, key_len: i32, out: i32, room: i32) -> Result<i32, Error> {
    read(
        c,
        cost::PROPERTY,
        [who, key, key_len, out, room],
        |host, who, key| host.property(who, key),
    )
}

fn value(c: Asker, who: i32, key: i32, key_len: i32, out: i32, room: i32) -> Result<i32, Error> {
    read(
        c,
        cost::VALUE,
        [who, key, key_len, out, room],
        |host, who, key| host.value(who, key),
    )
}

fn set_property(
    mut c: Asker,
    who: i32,
    key: i32,
    key_len: i32,
    value: i32,
    value_len: i32,
) -> Result<i32, Error> {
    let here = begin(&mut c, cost::SET_PROPERTY)?;
    let key = text(&mut c, key, key_len, limits::NAME)?;
    let value = text(&mut c, value, value_len, limits::TEXT_IN)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let (Some(name), Some(key), Some(value)) = (c.data().name(who), key, value) else {
        return Ok(NO);
    };
    if unsound(&value) {
        return Ok(NO);
    }
    c.data_mut().write(who, &key, &value)?;
    ask(&mut c, |host| host.set_property(&name, &key, &value)).map(i32::from)
}

fn input(
    mut c: Asker,
    who: i32,
    input: i32,
    input_len: i32,
    parameter: i32,
    parameter_len: i32,
) -> Result<i32, Error> {
    let here = begin(&mut c, cost::INPUT)?;
    let input = text(&mut c, input, input_len, limits::NAME)?;
    let parameter = text(&mut c, parameter, parameter_len, limits::TEXT_IN)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let (Some(who), Some(input), Some(parameter)) = (c.data().name(who), input, parameter) else {
        return Ok(NO);
    };
    if unsound(&parameter) {
        return Ok(NO);
    }
    ask(&mut c, |host| host.input(&who, &input, &parameter)).map(i32::from)
}

fn command(mut c: Asker, line: i32, len: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::COMMAND)?;
    let line = text(&mut c, line, len, limits::TEXT_IN)?;
    if !here {
        return Ok(NOT_NOW);
    }
    // One line is one line: no second one after a line's end.
    let Some(line) = line.filter(|l| !l.contains(char::is_control)) else {
        return Ok(NO);
    };
    ask(&mut c, |host| host.command(&line)).map(i32::from)
}

fn walk(mut c: Asker, who: i32, x: f64, z: f64, speed: f64) -> Result<i32, Error> {
    if !begin(&mut c, cost::WALK)? {
        return Ok(NOT_NOW);
    }
    let Some(who) = c.data().name(who) else {
        return Ok(NO);
    };
    if ![x, z, speed].into_iter().all(sensible) {
        return Ok(NO);
    }
    ask(&mut c, |host| host.walk(&who, x, z, speed)).map(i32::from)
}

fn ray(mut c: Asker, line: i32, ignore: i32, out: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::RAY)?;
    let mut line_numbers = [0.0f64; 6];
    for (number, bytes) in line_numbers
        .iter_mut()
        .zip(bytes(&c, line, 48)?.chunks_exact(8))
    {
        *number = f64::from_le_bytes(bytes.try_into().map_err(|_| outside())?);
    }
    bytes(&c, out, 36)?;
    if !here {
        return Ok(NOT_NOW);
    }
    if !line_numbers.into_iter().all(sensible) {
        return Ok(NO);
    }
    let [ax, ay, az, bx, by, bz] = line_numbers;
    let length = (bx - ax).abs() + (by - ay).abs() + (bz - az).abs();
    spend(&mut c, length as u64 * cost::RAY_UNIT)?;
    let ignore = c.data().name(ignore);
    let hit = ask(&mut c, |host| {
        host.ray([ax, ay, az], [bx, by, bz], ignore.as_deref().unwrap_or(""))
    })?;
    let Some(hit) = hit else { return Ok(NO) };
    let what = c.data_mut().handle(&hit.what)?;
    let out = bytes_mut(&mut c, out, 36)?;
    let [x, y, z] = hit.at.map(finite);
    put_numbers(out, &[x, y, z, finite(hit.distance)]);
    out[32..].copy_from_slice(&what.to_le_bytes());
    Ok(YES)
}

/// The names of a list of handles in the module's memory; an empty one for
/// a handle that is nobody's.
fn names(c: &Asker, at: i32, count: usize) -> Result<Vec<String>, Error> {
    let handles = bytes(c, at, count as i32 * 4)?.chunks_exact(4);
    Ok(handles
        .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .map(|who| {
            c.data()
                .name(who)
                .map_or_else(String::new, |n| n.to_string())
        })
        .collect())
}

#[allow(clippy::too_many_arguments)] // as the module gives them
fn near(
    mut c: Asker,
    from: i32,
    from_count: i32,
    to: i32,
    to_count: i32,
    radius: f64,
    most: i32,
    sight: i32,
    out: i32,
    room: i32,
) -> Result<i32, Error> {
    let here = begin(&mut c, cost::SMALL)?;
    let bytes_of = |count: i32, each: i32| {
        count
            .checked_mul(each)
            .filter(|n| *n >= 0)
            .ok_or_else(outside)
    };
    let bytes_of_room = bytes_of(room, 12)?;
    bytes(&c, out, bytes_of_room)?;
    bytes(&c, from, bytes_of(from_count, 4)?)?;
    bytes(&c, to, bytes_of(to_count, 4)?)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let count = |n: i32| usize::try_from(n).ok().filter(|n| *n <= limits::NEAR);
    let most = u32::try_from(most).ok().filter(|n| *n <= limits::NEAR_MOST);
    let (Some(from_count), Some(to_count), Some(most)) = (count(from_count), count(to_count), most)
    else {
        return Ok(NONE);
    };
    if !radius.is_finite() || radius < 0.0 {
        return Ok(NONE);
    }
    // No two places a game can name are further from each other.
    let radius = radius.min(limits::NUMBER * 4.0);
    spend(&mut c, (from_count + to_count) as u64 * cost::NEAR_NAME)?;
    let from = names(&c, from, from_count)?;
    let to = names(&c, to, to_count)?;
    if from.is_empty() || to.is_empty() || most == 0 {
        return Ok(0);
    }
    let sight = sight != 0;
    // What one of `from` could cost at the worst.
    let lines = if sight {
        to_count as u64 * (1 + (radius / 1024.0) as u64)
    } else {
        0
    };
    if lines > limits::NEAR_LINES {
        return Ok(NONE);
    }
    let worst = to_count as u64 * cost::NEAR_PAIR + lines * cost::NEAR_LINE;
    let mut found = Vec::new();
    let mut done = 0;
    while done < from.len() {
        // As many as are sure to be paid for, and always one: what that one
        // costs too much is little, and the last thing it does.
        let run = c.get_fuel()?.min(limits::NEAR_RUN) / worst;
        let run = (run as usize).clamp(1, from.len() - done);
        // `to` is looked up for each run.
        spend(&mut c, to_count as u64 * cost::NEAR_NAME)?;
        let asked = &from[done..done + run];
        let answer = ask(&mut c, |host| host.near(asked, &to, radius, most, sight))?;
        let fuel = answer
            .measured
            .saturating_mul(cost::NEAR_PAIR)
            .saturating_add(answer.lines.saturating_mul(cost::NEAR_LINE))
            .saturating_add((answer.found.len() as u64).saturating_mul(cost::NEAR_FOUND));
        spend(&mut c, fuel)?;
        for near in answer.found.iter().take(run * most as usize) {
            if near.from as usize >= run || near.to as usize >= to_count {
                continue;
            }
            let distance = finite(f64::from(near.distance)) as f32;
            found.extend((done as u32 + near.from).to_le_bytes());
            found.extend(near.to.to_le_bytes());
            found.extend(distance.to_le_bytes());
        }
        done += run;
    }
    let count = found.len() / 12;
    give(&mut c, found, out, bytes_of_room)?;
    Ok(count as i32)
}

fn listen(mut c: Asker, who: i32, output: i32, output_len: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::LISTEN)?;
    let output = text(&mut c, output, output_len, limits::NAME)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let Some(output) = output else { return Ok(NO) };
    let name = match who {
        0 => "".into(),
        _ => match c.data().name(who) {
            Some(name) => name,
            None => return Ok(NO),
        },
    };
    let listens = &mut c.data_mut().listens;
    let asked = (who, output);
    if listens.contains(&asked) {
        return Ok(YES);
    }
    if listens.len() >= limits::LISTENS {
        return Ok(NO);
    }
    listens.insert(asked.clone());
    ask(&mut c, |host| host.listen(&name, &asked.1))?;
    Ok(YES)
}

fn log(mut c: Asker, line: i32, len: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::LOG)?;
    let line = text(&mut c, line, len, limits::TEXT_IN)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let Some(line) = line else { return Ok(NO) };
    let state = c.data_mut();
    state.lines = state.lines.saturating_add(1);
    if state.lines > limits::LOG_LINES {
        if state.lines == limits::LOG_LINES + 1 {
            ask(&mut c, |host| {
                host.log("(more lines than a tick may write: the rest are left out)")
            })?;
        }
        return Ok(NO);
    }
    // No escape codes for a terminal that shows the console.
    let line = line.replace(|ch: char| ch.is_control(), " ");
    ask(&mut c, |host| host.log(&line))?;
    Ok(YES)
}

fn random(mut c: Asker) -> Result<f64, Error> {
    if !begin(&mut c, cost::SMALL)? {
        return Ok(-1.0);
    }
    ask(&mut c, |host| host.random()).map(finite)
}

fn time(mut c: Asker) -> Result<f64, Error> {
    if !begin(&mut c, cost::SMALL)? {
        return Ok(-1.0);
    }
    ask(&mut c, |host| host.time()).map(finite)
}

fn object(mut c: Asker, name: i32, len: i32) -> Result<i32, Error> {
    begin(&mut c, cost::SMALL)?;
    let name = text(&mut c, name, len, limits::NAME)?;
    if c.data().helper {
        return Ok(NOT_NOW);
    }
    c.data_mut().handle(name.as_deref().unwrap_or(""))
}

fn remembered(mut c: Asker, out: i32, room: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::LOG)?;
    bytes(&c, out, room)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let mut found = ask(&mut c, |host| host.remembered())?;
    if found.len() > limits::REMEMBERED {
        found.clear();
    }
    let len = found.len() as i32;
    give(&mut c, found.into_bytes(), out, room)?;
    Ok(len)
}

fn remember(mut c: Asker, words: i32, len: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::LOG)?;
    let words = text(&mut c, words, len, limits::REMEMBERED)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let Some(words) = words else { return Ok(NO) };
    ask(&mut c, |host| host.remember(&words))?;
    Ok(YES)
}

fn name(mut c: Asker, who: i32, out: i32, room: i32) -> Result<i32, Error> {
    begin(&mut c, cost::SMALL)?;
    bytes(&c, out, room)?;
    if c.data().helper {
        return Ok(NOT_NOW);
    }
    let name = c.data().name(who).map(|n| n.to_string());
    give_text(&mut c, name, out, room)
}

fn answer(mut c: Asker, out: i32, room: i32) -> Result<i32, Error> {
    begin(&mut c, cost::SMALL)?;
    if c.data().helper {
        bytes(&c, out, room)?;
        return Ok(NOT_NOW);
    }
    let held = std::mem::take(&mut c.data_mut().answer);
    let len = held.len() as i32;
    give(&mut c, held, out, room)?;
    Ok(len)
}

/// Give the part of `whole` from `offset` on that `room` holds. The length
/// of that part.
fn give_part(c: &mut Asker, whole: &[u8], offset: i32, out: i32, room: i32) -> Result<i32, Error> {
    // Unsigned, as an address is: past the end there is nothing.
    let from = usize::try_from(offset as u32).map_err(|_| outside())?;
    let rest = whole.get(from..).unwrap_or(&[]);
    let len = rest.len().min(bytes(c, out, room)?.len());
    spend(c, len as u64 / 8)?;
    bytes_mut(c, out, room)?[..len].copy_from_slice(&rest[..len]);
    Ok(len as i32)
}

fn data_names(mut c: Asker, offset: i32, out: i32, room: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::SMALL)?;
    bytes(&c, out, room)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let Some(data) = c.data().data.clone() else {
        return Ok(0);
    };
    give_part(&mut c, &data.list, offset, out, room)
}

/// A data file, by a name that is in the list: nothing else is ever asked
/// for. One that is not the last one read is charged for all its bytes, each
/// time, before the module sees any; if that is more than it has left, it
/// stops, so Fio reads at most one file that is not paid for.
fn open(c: &mut Asker, name: &str) -> Result<Option<Arc<[u8]>>, Error> {
    if let Some((held, bytes)) = &c.data().held {
        if held == name {
            return Ok(Some(bytes.clone()));
        }
    }
    let Some(data) = c.data().data.clone().filter(|d| d.names.contains(name)) else {
        return Ok(None);
    };
    if c.data().gone.contains(name) {
        return Ok(None);
    }
    spend(c, cost::DATA_OPEN)?;
    // Let go of the last one first, so that there are never two.
    c.data_mut().held = None;
    let found = caught(c, || data.files.read(name))?;
    let Some(found) = found.filter(|f| f.len() <= limits::DATA_FILE_BYTES) else {
        // It may have taken as long as any to find out: charged as the
        // largest, and not tried again.
        c.data_mut().gone.insert(name.to_owned());
        spend(c, limits::DATA_FILE_BYTES as u64 / cost::DATA_BYTES)?;
        return Ok(None);
    };
    spend(c, found.len() as u64 / cost::DATA_BYTES)?;
    c.data_mut().held = Some((name.to_owned(), found.clone()));
    Ok(Some(found))
}

fn data_size(mut c: Asker, name: i32, name_len: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::SMALL)?;
    let name = text(&mut c, name, name_len, limits::DATA_NAME)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let Some(name) = name else { return Ok(NONE) };
    Ok(open(&mut c, &name)?.map_or(NONE, |f| f.len() as i32))
}

fn data_read(
    mut c: Asker,
    name: i32,
    name_len: i32,
    offset: i32,
    out: i32,
    room: i32,
) -> Result<i32, Error> {
    let here = begin(&mut c, cost::SMALL)?;
    let name = text(&mut c, name, name_len, limits::DATA_NAME)?;
    bytes(&c, out, room)?;
    if !here {
        return Ok(NOT_NOW);
    }
    let Some(name) = name else { return Ok(NONE) };
    match open(&mut c, &name)? {
        Some(file) => give_part(&mut c, &file, offset, out, room),
        None => Ok(NONE),
    }
}

fn start_helpers(mut c: Asker, count: i32) -> Result<i32, Error> {
    if !begin(&mut c, cost::SMALL)? {
        return Ok(NOT_NOW);
    }
    let state = c.data();
    let count = u32::try_from(count)
        .ok()
        .filter(|n| *n <= limits::HELPERS && state.may_start && state.helpers.is_none());
    let Some(count) = count else { return Ok(NO) };
    let fuel = helpers::fuel_to_start(count, state.setup);
    spend(&mut c, fuel)?;
    // They are started when this call into the module is over.
    c.data_mut().helpers = Some(count);
    Ok(YES)
}

fn give_job(mut c: Asker, helper: i32, job: i32, len: i32) -> Result<i32, Error> {
    let here = begin(&mut c, cost::SMALL)?;
    bytes(&c, job, len)?;
    if !here {
        return Ok(NOT_NOW);
    }
    // The jobs before it are added up.
    let before = c.data().jobs.len() as u64;
    spend(&mut c, before)?;
    let job = bytes(&c, job, len)?;
    let state = c.data();
    let helper = u32::try_from(helper)
        .ok()
        .filter(|h| state.helpers.is_some_and(|count| *h < count))
        .filter(|_| !state.loading && helpers::has_room(state, job.len()));
    let Some(helper) = helper else { return Ok(NO) };
    let bytes = job.to_vec();
    spend(&mut c, bytes.len() as u64 / 8)?;
    c.data_mut().jobs.push(Message { helper, bytes });
    Ok(YES)
}

pub fn define(linker: &mut Linker<State>) -> Result<(), Error> {
    linker
        .func_wrap(MODULE, "find", find)?
        .func_wrap(MODULE, "position", position)?
        .func_wrap(MODULE, "positions", positions)?
        .func_wrap(MODULE, "property", property)?
        .func_wrap(MODULE, "set_property", set_property)?
        .func_wrap(MODULE, "value", value)?
        .func_wrap(MODULE, "input", input)?
        .func_wrap(MODULE, "command", command)?
        .func_wrap(MODULE, "walk", walk)?
        .func_wrap(MODULE, "ray", ray)?
        .func_wrap(MODULE, "listen", listen)?
        .func_wrap(MODULE, "log", log)?
        .func_wrap(MODULE, "random", random)?
        .func_wrap(MODULE, "remembered", remembered)?
        .func_wrap(MODULE, "remember", remember)?
        .func_wrap(MODULE, "time", time)?
        .func_wrap(MODULE, "object", object)?
        .func_wrap(MODULE, "name", name)?
        .func_wrap(MODULE, "answer", answer)?
        .func_wrap(MODULE, "data_names", data_names)?
        .func_wrap(MODULE, "data_size", data_size)?
        .func_wrap(MODULE, "data_read", data_read)?
        .func_wrap(MODULE, "near", near)?
        .func_wrap(MODULE, "helpers", start_helpers)?
        .func_wrap(MODULE, "give", give_job)?;
    Ok(())
}
