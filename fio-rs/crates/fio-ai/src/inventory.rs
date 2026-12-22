//! What a monster carries (Rust only; owner, 2026-12-22; PARITY.md,
//! "Monsters' inventories and weapons"): names and counts in its own record
//! (`inventory`), so they are saved, streamed and put back by Stop as its
//! health is. Off unless `inventory_enabled` says so. A name is anything a
//! game wants; Fio itself knows `gun1`, `gun2` and `gun3` (its weapons), the
//! names doors know their keys by, and, on a monster with Limited ammo,
//! `ammo`: its shots, which are kept where they always are.

use fio_json::{Map, Value};
use fio_world::{Handle, World};

use crate::props::{monster_type, py_int, truthy};
use crate::supplies;

/// Whether it carries things at all.
pub fn on(p: &Map) -> bool {
    truthy(p, "inventory_enabled")
}

/// Whether it picks up weapons and chooses among them: walkers only.
pub fn armed(p: &Map) -> bool {
    truthy(p, "uses_weapons") && on(p) && monster_type(p) != "flying"
}

pub fn takes_keys(p: &Map) -> bool {
    truthy(p, "takes_keys") && on(p)
}

/// How many of `name` it has.
pub fn count(p: &Map, name: &str) -> i64 {
    if !on(p) {
        0
    } else if name == supplies::AMMO && supplies::limited(p) {
        supplies::ammo(p)
    } else {
        let held = p.get("inventory").and_then(Value::as_object);
        held.and_then(|m| m.get(name)).and_then(py_int).unwrap_or(0).max(0)
    }
}

/// What it has, in the order it was given (its shots apart).
pub fn contents(p: &Map) -> Vec<(String, i64)> {
    let held = p.get("inventory").and_then(Value::as_object).filter(|_| on(p));
    let held = held.into_iter().flat_map(Map::iter);
    held.filter_map(|(k, v)| Some((k.to_string(), py_int(v).filter(|n| *n > 0)?))).collect()
}

/// `p`'s property, and its value, that make it carry `n` of `name`.
pub fn with(p: &Map, name: &str, n: i64) -> (&'static str, Value) {
    let n = n.max(0);
    if name == supplies::AMMO && supplies::limited(p) {
        return (supplies::AMMO, Value::Int(n));
    }
    let mut held = p.get("inventory").and_then(Value::as_object).cloned().unwrap_or_default();
    if n > 0 {
        held.insert(name, Value::Int(n));
    } else {
        held.remove(name);
    }
    ("inventory", Value::Object(held))
}

/// Whether `monster` has the key called `key` (doors: `door_key_name`).
pub fn has_key(world: &World, monster: Handle, key: &str) -> bool {
    !key.is_empty() && count(crate::ai::props(world, monster), key) > 0
}
