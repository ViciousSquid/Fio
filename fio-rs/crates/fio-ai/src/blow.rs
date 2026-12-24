//! What a blow is: who struck it, how and with what. The host asks the game's
//! code about it before it lands ([`MonsterHost::before_hit`]), and says by it
//! who killed whom (`OnDeath`). Rust only.
//!
//! [`MonsterHost::before_hit`]: crate::host::MonsterHost::before_hit

use fio_json::Value;
use fio_world::{Handle, ObjectRef};

use crate::ai::Cx;
use crate::host::props_of;

/// Who did something.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Nobody,
    /// A monster, or a Prop.
    Object(ObjectRef),
    /// A player, by id.
    Player(u32),
}

impl From<Handle> for By {
    fn from(thing: Handle) -> By {
        By::Object(ObjectRef::Thing(thing))
    }
}

/// The kinds of blow (`fio_game::Hit`).
pub const KINDS: [&str; 10] = [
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

/// A blow about to land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blow {
    /// One of [`KINDS`].
    pub kind: &'static str,
    pub by: By,
    /// The weapon's item name, or empty.
    pub weapon: &'static str,
    /// Where it comes from (`None`: from where the victim is).
    pub from: Option<[f64; 3]>,
}

impl Blow {
    pub fn new(kind: &'static str, by: By) -> Blow {
        Blow {
            kind,
            by,
            weapon: "",
            from: None,
        }
    }
    pub fn with(self, weapon: &'static str) -> Blow {
        Blow { weapon, ..self }
    }
    pub fn from(self, at: [f64; 3]) -> Blow {
        Blow {
            from: Some(at),
            ..self
        }
    }
}

/// What whole damage a game's answer is to one whose health is whole: to the
/// nearest.
fn whole(told: f64) -> i64 {
    told.round().clamp(-1e9, 1e9) as i64
}

/// `health` with `more`, up to `top`; one above it already keeps what it has.
fn healed(health: i64, more: i64, top: i64) -> i64 {
    health.saturating_add(more).min(top).max(health)
}

/// The whole damage `blow` does to `monster`, once the game's code has been
/// asked. `None` when it hurts nothing: what it heals instead, up to the
/// health the monster began with, is healed.
pub fn lands(cx: &mut Cx, monster: Handle, damage: i64, blow: &Blow) -> Option<i64> {
    let Some(told) = cx
        .host
        .before_hit(cx.world, monster, None, damage as f64, blow)
    else {
        return Some(damage);
    };
    let told = whole(told);
    if told < 0 {
        let p = props_of(cx.world, monster)?;
        let health = crate::supplies::health(p);
        let top = cx
            .host
            .began_with(monster, (health, crate::supplies::ammo(p)))
            .0;
        let health = healed(health, -told, top);
        cx.world
            .set_thing_property(monster, "health", Value::Int(health));
    }
    (told > 0).then_some(told)
}
