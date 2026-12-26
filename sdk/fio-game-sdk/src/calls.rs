//! Fio's calls as they are, each in a safe wrapper: every pointer given is
//! to memory the wrapper holds, with its true length.

use crate::{Near, Object};

macro_rules! imports {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = $none:expr;)*) => {
        #[cfg(target_arch = "wasm32")]
        mod raw {
            use super::{Met, Near, Object};

            #[link(wasm_import_module = "fio")]
            extern "C" {
                $(pub fn $name($($arg: $ty),*) -> $ret;)*
            }
        }

        /// Off WebAssembly (a game's own unit tests) there is no Fio: each
        /// call answers as if there were no world.
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::too_many_arguments, clippy::missing_safety_doc)]
        mod raw {
            use super::{Met, Near, Object};

            $(pub unsafe fn $name($(_: $ty),*) -> $ret { $none })*
        }
    };
}

imports! {
    fn find(kind: *const u8, len: usize, out: *mut Object, room: usize) -> i32 = -2;
    fn position(who: Object, out: *mut f64) -> i32 = -2;
    fn positions(whos: *const Object, count: usize, out: *mut f64) -> i32 = -2;
    fn property(who: Object, key: *const u8, key_len: usize, out: *mut u8, room: usize) -> i32 = -2;
    fn set_property(who: Object, key: *const u8, key_len: usize, value: *const u8, value_len: usize) -> i32 = -2;
    fn value(who: Object, key: *const u8, key_len: usize, out: *mut u8, room: usize) -> i32 = -2;
    fn input(who: Object, input: *const u8, input_len: usize, parameter: *const u8, parameter_len: usize) -> i32 = -2;
    fn command(line: *const u8, len: usize) -> i32 = -2;
    fn walk(who: Object, x: f64, z: f64, speed: f64) -> i32 = -2;
    fn ray(line: *const f64, ignore: Object, out: *mut Met) -> i32 = -2;
    fn listen(who: Object, output: *const u8, len: usize) -> i32 = -2;
    fn log(line: *const u8, len: usize) -> i32 = -2;
    fn random() -> f64 = -1.0;
    fn time() -> f64 = -1.0;
    fn remembered(out: *mut u8, room: usize) -> i32 = -2;
    fn remember(text: *const u8, len: usize) -> i32 = -2;
    fn object(name: *const u8, len: usize) -> Object = Object::NONE;
    fn name(who: Object, out: *mut u8, room: usize) -> i32 = -2;
    fn answer(out: *mut u8, room: usize) -> i32 = 0;
    fn near(from: *const Object, from_count: usize, to: *const Object, to_count: usize, radius: f64, most: u32, sight: i32, out: *mut Near, room: usize) -> i32 = -2;
    fn helpers(count: u32) -> i32 = -2;
    fn give(helper: u32, job: *const u8, len: usize) -> i32 = -2;
    fn data_names(offset: usize, out: *mut u8, room: usize) -> i32 = -2;
    fn data_size(name: *const u8, len: usize) -> i32 = -2;
    fn data_read(name: *const u8, len: usize, offset: usize, out: *mut u8, room: usize) -> i32 = -2;
}

/// What `ray` writes: 36 bytes.
#[repr(C)]
struct Met {
    at: [f64; 3],
    distance: f64,
    what: Object,
}

/// A length, or `None` for the answers below 0.
fn length(answer: i32) -> Option<usize> {
    usize::try_from(answer).ok()
}

// SAFETY, for all below: each pointer comes from a slice, a string or a local
// that outlives the call, with its own length; Fio writes only whole numbers
// of the types they point to, for which every bit pattern is a value.

pub fn find(kind: &str, found: &mut [Object]) -> usize {
    length(unsafe { raw::find(kind.as_ptr(), kind.len(), found.as_mut_ptr(), found.len()) })
        .unwrap_or(0)
}

pub fn position(who: Object, at: &mut [f64; 3]) -> bool {
    unsafe { raw::position(who, at.as_mut_ptr()) == 1 }
}

pub fn positions(whos: &[Object], places: &mut [[f64; 3]]) {
    assert_eq!(whos.len(), places.len());
    unsafe { raw::positions(whos.as_ptr(), whos.len(), places.as_mut_ptr().cast()) };
}

pub fn property(who: Object, key: &str, room: &mut [u8]) -> Option<usize> {
    length(unsafe { raw::property(who, key.as_ptr(), key.len(), room.as_mut_ptr(), room.len()) })
}

pub fn set_property(who: Object, key: &str, value: &str) -> bool {
    unsafe { raw::set_property(who, key.as_ptr(), key.len(), value.as_ptr(), value.len()) == 1 }
}

pub fn value(who: Object, key: &str, room: &mut [u8]) -> Option<usize> {
    length(unsafe { raw::value(who, key.as_ptr(), key.len(), room.as_mut_ptr(), room.len()) })
}

pub fn input(who: Object, input: &str, parameter: &str) -> bool {
    unsafe {
        raw::input(
            who,
            input.as_ptr(),
            input.len(),
            parameter.as_ptr(),
            parameter.len(),
        ) == 1
    }
}

pub fn command(line: &str) -> bool {
    unsafe { raw::command(line.as_ptr(), line.len()) == 1 }
}

pub fn walk(who: Object, x: f64, z: f64, speed: f64) -> bool {
    unsafe { raw::walk(who, x, z, speed) == 1 }
}

pub fn ray(line: [[f64; 3]; 2], ignore: Object) -> Option<([f64; 3], f64, Object)> {
    let mut met = Met {
        at: [0.0; 3],
        distance: 0.0,
        what: Object::NONE,
    };
    let hit = unsafe { raw::ray(line.as_ptr().cast(), ignore, &mut met) } == 1;
    hit.then_some((met.at, met.distance, met.what))
}

pub fn listen(who: Object, output: &str) -> bool {
    unsafe { raw::listen(who, output.as_ptr(), output.len()) == 1 }
}

pub fn log(line: &str) {
    unsafe { raw::log(line.as_ptr(), line.len()) };
}

pub fn random() -> f64 {
    unsafe { raw::random() }
}

pub fn remembered(room: &mut [u8]) -> Option<usize> {
    length(unsafe { raw::remembered(room.as_mut_ptr(), room.len()) })
}

pub fn remember(text: &str) -> bool {
    unsafe { raw::remember(text.as_ptr(), text.len()) == 1 }
}

pub fn time() -> f64 {
    unsafe { raw::time() }
}

pub fn object(name: &str) -> Object {
    unsafe { raw::object(name.as_ptr(), name.len()) }
}

pub fn name(who: Object, room: &mut [u8]) -> Option<usize> {
    length(unsafe { raw::name(who, room.as_mut_ptr(), room.len()) })
}

/// What the last answer that had no room was: bytes, or objects.
pub fn answer<T: Plain>(out: &mut [T]) {
    unsafe { raw::answer(out.as_mut_ptr().cast(), std::mem::size_of_val(out)) };
}

pub fn near(
    [from, to]: [&[Object]; 2],
    radius: f64,
    most: u32,
    sight: bool,
    out: &mut [Near],
) -> Option<usize> {
    length(unsafe {
        raw::near(
            from.as_ptr(),
            from.len(),
            to.as_ptr(),
            to.len(),
            radius,
            most,
            sight.into(),
            out.as_mut_ptr(),
            out.len(),
        )
    })
}

pub fn helpers(count: u32) -> bool {
    unsafe { raw::helpers(count) == 1 }
}

pub fn give(helper: u32, job: &[u8]) -> bool {
    unsafe { raw::give(helper, job.as_ptr(), job.len()) == 1 }
}

pub fn data_names(offset: usize, out: &mut [u8]) -> usize {
    length(unsafe { raw::data_names(offset, out.as_mut_ptr(), out.len()) }).unwrap_or(0)
}

pub fn data_size(name: &str) -> Option<usize> {
    length(unsafe { raw::data_size(name.as_ptr(), name.len()) })
}

pub fn data_read(name: &str, offset: usize, out: &mut [u8]) -> Option<usize> {
    length(unsafe {
        raw::data_read(
            name.as_ptr(),
            name.len(),
            offset,
            out.as_mut_ptr(),
            out.len(),
        )
    })
}

/// Types any bytes are a value of.
pub trait Plain {}
impl Plain for u8 {}
impl Plain for Object {}
impl Plain for Near {}
