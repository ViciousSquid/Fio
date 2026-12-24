//! A cutscene's `fight` events: monsters handed to the monster AI for a
//! while, then put back as they were.
//!
//! Python reference: `engine/cutscene_runtime.py::{_update_json_fights,
//! _restore_json_fights}`. From its time and for its duration, each
//! attacker is enabled, awake and after the fight's first defender
//! (`_aggro_target`); then `disabled`, `awake`, `_aggro_target` and
//! `target_name` are what they were. The AI does the rest: it runs while
//! the cinematic holds the player.

use fio_ai::projectile::owner_key;
use fio_json::{Map, Value};
use fio_world::journal::{STATE, VISIBILITY};
use fio_world::Handle;

use super::{is_monster, number, set_prop, thing_props, Cx, JsonCutscene};

/// The properties a fight writes, in the order it does.
const WRITTEN: [&str; 4] = ["disabled", "awake", "_aggro_target", "target_name"];

/// The aggro of an attacker whose first defender is no monster: it names
/// none, so the AI drops it and picks its own target (Python: the `id()` of
/// an object `monster_by_id` does not have).
const NO_MONSTER: i64 = -1;

/// One `fight` event, parsed once.
#[derive(Clone, Debug, PartialEq)]
pub struct Fight {
    start: f64,
    end: f64,
    defenders: Vec<String>,
    attackers: Vec<String>,
}

/// What an attacker had in [`WRITTEN`] before the fight.
pub type Before = [Option<Value>; 4];

impl Fight {
    pub fn parse(event: &Map) -> Fight {
        let ids = |key: &str| -> Vec<String> {
            event
                .get(key)
                .and_then(Value::as_array)
                .map(|a| a.iter().map(fio_logic::pystr::py_str).collect())
                .unwrap_or_default()
        };
        let start = number(event.get("time"), 0.0);
        Fight {
            start,
            end: start + number(event.get("duration"), 0.0).max(0.0),
            defenders: ids("defenders"),
            attackers: ids("attackers"),
        }
    }
}

fn put_back(cx: &mut Cx<'_>, monster: Handle, before: Before) {
    for (key, value) in WRITTEN.into_iter().zip(before) {
        let flags = if key == "disabled" {
            STATE | VISIBILITY
        } else {
            0
        };
        set_prop(cx, monster, key, value, flags);
    }
}

/// `_restore_json_fights(cs)`.
pub fn restore_all(cx: &mut Cx<'_>, json: &mut JsonCutscene) {
    for (_, attackers) in json.fighting.drain(..) {
        for (monster, before) in attackers {
            if cx.world.things.row(monster).is_some() {
                put_back(cx, monster, before);
            }
        }
    }
}

/// `_update_json_fights(cs, elapsed)`: the fights that begin now begun, the
/// ones that are over ended. Those still to come are not looked at.
pub fn update(cx: &mut Cx<'_>, json: &mut JsonCutscene, elapsed: f64) {
    while json
        .fights
        .get(json.next_fight)
        .is_some_and(|f| f.start <= elapsed)
    {
        json.waiting.push(json.next_fight);
        json.next_fight += 1;
    }
    let mut due = std::mem::take(&mut json.waiting);
    due.extend(json.fighting.iter().map(|(i, _)| *i));
    due.sort_unstable();
    for &index in &due {
        let fight = &json.fights[index];
        let going = json.fighting.iter().position(|(i, _)| *i == index);
        match going {
            None if fight.start <= elapsed && elapsed < fight.end => {
                // An entity by its UUID, an actor of this cutscene first:
                // `Some(None)` is one that is no thing (a brush).
                let find = |cx: &Cx<'_>, id: &String| -> Option<Option<Handle>> {
                    if let Some(a) = json.actors.iter().find(|a| a.id == *id) {
                        return Some(Some(a.thing));
                    }
                    cx.index
                        .find_by_id(cx.world, id)
                        .map(|e| cx.index.thing_handle(e))
                };
                let Some(target) = fight.defenders.iter().find_map(|id| find(cx, id)) else {
                    continue;
                };
                let aggro = target
                    .filter(|&h| is_monster(cx.world, h))
                    .map_or(NO_MONSTER, owner_key);
                let mut attackers = Vec::new();
                for id in &fight.attackers {
                    let Some(h) = find(cx, id).flatten().filter(|&h| is_monster(cx.world, h))
                    else {
                        continue;
                    };
                    let Some(props) = thing_props(cx.world, h) else {
                        continue;
                    };
                    attackers.push((h, WRITTEN.map(|key| props.get(key).cloned())));
                    let now = [
                        Some(Value::Bool(false)),
                        Some(Value::Bool(true)),
                        Some(Value::Int(aggro)),
                        None,
                    ];
                    put_back(cx, h, now);
                }
                json.fighting.push((index, attackers));
            }
            Some(k) if elapsed >= fight.end => {
                let (_, attackers) = json.fighting.remove(k);
                for (monster, before) in attackers {
                    if cx.world.things.row(monster).is_some() {
                        put_back(cx, monster, before);
                    }
                }
            }
            _ => {}
        }
    }
    let going = |i: &usize| json.fighting.iter().any(|(f, _)| f == i);
    due.retain(|i| elapsed < json.fights[*i].end && !going(i));
    json.waiting = due;
}
