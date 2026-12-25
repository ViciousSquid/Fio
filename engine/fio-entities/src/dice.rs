//! LogicDice: what a map's connections ask for rolls, random numbers and odds
//! (`fio_logic::dice` answers). Rust only.

use crate::class::EntityClass;
use crate::core_types::{b, s};

/// What the editor shows it by.
pub const DICE_SPRITE: &str = "assets/sprites/logic_dice.png";

pub(crate) fn class() -> EntityClass {
    let defaults = [
        ("dice", s("1d20")),
        // Empty: nothing to reach, so neither OnSuccess nor OnFailure.
        ("target", s("")),
        // "no", "advantage" or "disadvantage".
        ("twice", s("no")),
        ("label", s("")),
        // On the screen, in a box, as they fall.
        ("show", b(true)),
        // How large: 1 is its usual size; "400x200" gives the box's own.
        ("box_scale", s("1")),
        ("box_size", s("")),
        // Its own, if its numbers are not to be the map's.
        ("seed", s("")),
        ("disabled", b(false)),
    ];
    let defaults = defaults.into_iter().map(|(k, v)| (k.to_string(), v));
    EntityClass::declarative("LogicDice", "Thing", Some("logic_dice"), defaults.collect())
        .placeable(Some("Logic"))
}
