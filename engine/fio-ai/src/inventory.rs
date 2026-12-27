//! What a monster carries (Rust only; owner, 2026-12-22; PARITY.md,
//! "Monsters' inventories and weapons"): names and counts in its own record
//! (`inventory`), so they are saved, streamed and put back by Stop as its
//! health is. Off unless `inventory_enabled` says so. A name is anything a
//! game wants; Fio itself knows `gun1`, `gun2` and `gun3` (its weapons), the
//! names doors know their keys by, and, on a monster with Limited ammo,
//! `ammo`: its shots, which are kept where they always are. `rockets` are what
//! `gun3` shoots: one that has that, and does not say how many, has it loaded.

use fio_json::{Map, Value};

use crate::props::{py_int, truthy};
use crate::supplies;

/// Whether it carries things at all.
pub fn on(p: &Map) -> bool {
    truthy(p, "inventory_enabled")
}

/// How many of `name` it has.
pub fn count(p: &Map, name: &str) -> i64 {
    if !on(p) {
        0
    } else if name == supplies::AMMO && supplies::limited(p) {
        supplies::ammo(p)
    } else {
        let held = p.get("inventory").and_then(Value::as_object);
        held.and_then(|m| m.get(name))
            .and_then(py_int)
            .unwrap_or_else(|| {
                if name == supplies::ROCKETS {
                    loaded(p)
                } else {
                    0
                }
            })
            .max(0)
    }
}

/// The rockets of one that counts its shots and has the launcher for them,
/// but does not say how many.
fn loaded(p: &Map) -> i64 {
    let held = p.get("inventory").and_then(Value::as_object);
    let silent = held.filter(|h| supplies::limited(p) && !h.contains_key(supplies::ROCKETS));
    let gun = silent.and_then(|h| h.get(supplies::LAUNCHER));
    match gun.and_then(py_int) {
        Some(1..) => supplies::LOADED_ROCKETS,
        _ => 0,
    }
}

/// What it has, in the order it was given (its shots apart).
pub fn contents(p: &Map) -> Vec<(String, i64)> {
    let held = p
        .get("inventory")
        .and_then(Value::as_object)
        .filter(|_| on(p));
    let loaded = held.map_or(0, |_| loaded(p));
    let held = held.into_iter().flat_map(Map::iter);
    let held = held.filter_map(|(k, v)| Some((k.to_string(), py_int(v).filter(|n| *n > 0)?)));
    let loaded = (loaded > 0).then(|| (supplies::ROCKETS.to_string(), loaded));
    // (The rockets first: who has the launcher taken has them no more.)
    loaded.into_iter().chain(held).collect()
}

/// `p`'s property, and its value, that make it carry `n` of `name`.
pub fn with(p: &Map, name: &str, n: i64) -> (&'static str, Value) {
    let n = n.max(0);
    if name == supplies::AMMO && supplies::limited(p) {
        return (supplies::AMMO, Value::Int(n));
    }
    let mut held = p
        .get("inventory")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    // (None left is not the same as none said.)
    if n > 0 || name == supplies::ROCKETS && supplies::limited(p) {
        held.insert(name, Value::Int(n));
    } else {
        held.remove(name);
    }
    ("inventory", Value::Object(held))
}
