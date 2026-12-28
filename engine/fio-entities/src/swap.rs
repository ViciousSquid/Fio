//! LogicSwap: which things of a map are swapped for which others, as Play
//! starts and when it is told to (`fio_logic::swap` reads it). Rust only.

use fio_json::Value;

use crate::class::EntityClass;
use crate::core_types::{b, s};

/// What the editor shows it by.
pub const SWAP_SPRITE: &str = "assets/sprites/logic_swap.png";

pub(crate) fn class() -> EntityClass {
    let defaults = [
        // The UUIDs of what it changes: objects and visgroups.
        ("targets", Value::Array(Vec::new())),
        // Each with a `name`, a `chance`, a `when` and `rows` of this for
        // that.
        ("looks", Value::Array(Vec::new())),
        // "one" for all, "each" its own, or "deal".
        ("pick", s("one")),
        ("on_play", b(true)),
        ("no_repeat", b(false)),
        // In play, only while no player can see what changes.
        ("unseen", b(false)),
        ("disabled", b(false)),
    ];
    let defaults = defaults.into_iter().map(|(k, v)| (k.to_string(), v));
    EntityClass::declarative("LogicSwap", "Thing", Some("logic_swap"), defaults.collect())
        .placeable(Some("Logic"))
}
