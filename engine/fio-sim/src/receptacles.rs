//! Receptacles in Play: a Prop with a `category`, dropped while the player
//! looks at a receptacle that takes it, is put into its next free slot and
//! stays there, until its own `Reset` or the receptacle's. (Python Fio's
//! Tidy plugin, `plugins/tidy/runtime.py`.)
//!
//! The hands are the Prop runtime's ([`Pickups`]), so this is part of it:
//! a drop asks [`Pickups::stow`] first, and the inputs come back through
//! its requests. That a Prop is put away is on the Prop ([`CARRIED_BEFORE`]),
//! so a saved game brings it back. What that means for a goal is
//! [`crate::goals`]'.

use crate::pickups::{Cx, Pickups};
use fio_ai::props::py_float;
use fio_json::{Map, Value};
use fio_logic::pystr::{py_int_of, py_str, PyInt};
use fio_math::DVec3;
use fio_physics::rigid::{mat_vec, qmat, quat_from_rotation};
use fio_world::{Handle, Kind, ObjectRef, World};
use std::collections::HashMap;

/// `PLACE_AIM_DOT`.
const AIM: f64 = 0.55;
/// What `carry_enabled` was before the Prop was put away, and what Tidy's
/// saved games call it.
const CARRIED_BEFORE: &str = "_put_away_carry_enabled";
const CARRIED_BEFORE_TIDY: &str = "_tidy_previous_carry_enabled";

/// The most slots a receptacle has.
const MOST_SLOTS: i64 = 100_000;

#[derive(Debug)]
struct Receptacle {
    thing: Handle,
    /// What it takes, how far from the eye, and how many.
    accepts: String,
    reach: f64,
    capacity: usize,
    /// What is in each slot, as far as the last that was ever full.
    slots: Vec<Option<Handle>>,
    said_full: bool,
}

impl Receptacle {
    fn of(thing: Handle, p: &Map) -> Receptacle {
        let mut r = Receptacle {
            thing,
            accepts: String::new(),
            reach: 0.0,
            capacity: 0,
            slots: Vec::new(),
            said_full: false,
        };
        r.read(p);
        r
    }

    fn read(&mut self, p: &Map) {
        self.accepts = word(p, "accepts", "any");
        self.reach = p.get("reach").and_then(py_float).unwrap_or(140.0);
        self.capacity = whole(p, "capacity", 24).clamp(0, MOST_SLOTS) as usize;
    }

    fn filled(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    fn free_slot(&self) -> usize {
        self.slots
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.slots.len())
    }

    fn put(&mut self, slot: usize, h: Handle) {
        if self.slots.len() <= slot {
            self.slots.resize(slot + 1, None);
        }
        self.slots[slot] = Some(h);
    }
}

/// The session's receptacles and what is in them.
#[derive(Debug, Default)]
pub struct Receptacles {
    list: Vec<Receptacle>,
    /// The Props put away: which receptacle's, and its slot.
    inside: HashMap<Handle, (usize, usize)>,
}

/// `str(props.get(key, default)).strip().lower()`.
pub(crate) fn word(p: &Map, key: &str, default: &str) -> String {
    p.get(key)
        .map_or_else(|| default.to_string(), py_str)
        .trim()
        .to_lowercase()
}

pub(crate) fn any(word: &str) -> bool {
    matches!(word, "" | "any" | "*")
}

/// A Prop's category, if it has one.
pub(crate) fn category(p: &Map) -> Option<String> {
    let value = p.get("category").filter(|v| !matches!(v, Value::Null))?;
    Some(py_str(value).trim().to_lowercase()).filter(|c| !c.is_empty())
}

/// `int(value)`.
pub(crate) fn py_int(v: &Value) -> Option<i64> {
    match py_int_of(v) {
        Ok(PyInt::Small(n)) => i64::try_from(n).ok(),
        _ => None,
    }
}

fn whole(p: &Map, key: &str, default: i64) -> i64 {
    p.get(key).and_then(py_int).unwrap_or(default)
}

/// `[float(v[0]), float(v[1]), float(v[2])]`, or `default`.
fn three(p: &Map, key: &str, default: [f64; 3]) -> [f64; 3] {
    let Some(Value::Array(a)) = p.get(key) else {
        return default;
    };
    match (
        a.first().and_then(py_float),
        a.get(1).and_then(py_float),
        a.get(2).map_or(Some(0.0), py_float),
    ) {
        (Some(x), Some(y), Some(z)) => [x, y, z],
        _ => default,
    }
}

/// Where slot `index` of a receptacle at `at` is (`slot_world_pos`), turned
/// as the receptacle is.
pub fn slot_at(p: &Map, at: DVec3, index: usize) -> DVec3 {
    let cols = whole(p, "slot_cols", 6).max(1) as usize;
    let step = three(p, "slot_spacing", [28.0, 40.0, 0.0]);
    let off = three(p, "slot_offset", [0.0; 3]);
    let (col, row) = ((index % cols) as f64, (index / cols) as f64);
    let across = (col - (cols as f64 - 1.0) / 2.0) * step[0];
    let to = [
        off[0] + across,
        off[1] + row * step[1],
        off[2] + row * step[2],
    ];
    let turn = three(p, "rotation", [0.0; 3]);
    let to = if turn == [0.0; 3] {
        to
    } else {
        mat_vec(&qmat(quat_from_rotation(turn)), to)
    };
    DVec3::new(at.x + to[0], at.y + to[1], at.z + to[2])
}

/// The slot of a receptacle at `at` that `place` would be: [`slot_at`]
/// backwards, near enough to try.
fn slot_near(p: &Map, at: DVec3, place: DVec3) -> usize {
    let cols = whole(p, "slot_cols", 6).max(1);
    let step = three(p, "slot_spacing", [28.0, 40.0, 0.0]);
    let off = three(p, "slot_offset", [0.0; 3]);
    let m = qmat(quat_from_rotation(three(p, "rotation", [0.0; 3])));
    let d = [place.x - at.x, place.y - at.y, place.z - at.z];
    let local: [f64; 3] =
        std::array::from_fn(|k| m[0][k] * d[0] + m[1][k] * d[1] + m[2][k] * d[2] - off[k]);
    let steps = |k: usize| {
        if step[k] == 0.0 {
            0.0
        } else {
            local[k] / step[k]
        }
    };
    let col = (steps(0) + (cols as f64 - 1.0) / 2.0)
        .round()
        .clamp(0.0, cols as f64 - 1.0) as i64;
    let row = if step[1] != 0.0 { steps(1) } else { steps(2) }
        .round()
        .clamp(0.0, MOST_SLOTS as f64) as i64;
    row.saturating_mul(cols).saturating_add(col) as usize
}

/// Whether the Prop is put away.
fn is_away(p: &Map) -> bool {
    p.contains_key(CARRIED_BEFORE) || p.contains_key(CARRIED_BEFORE_TIDY)
}

impl Receptacles {
    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub(crate) fn holds(&self, h: Handle) -> bool {
        self.inside.contains_key(&h)
    }

    /// Those of `world`, with what is in them already: a saved game's, or a
    /// map's that kept what Play did.
    pub(crate) fn of(world: &World) -> Receptacles {
        let t = &world.things;
        let list: Vec<Receptacle> = (0..t.len())
            .filter(|&r| t.kinds[r] == Kind::Receptacle)
            .map(|r| Receptacle::of(t.handle(r), &t.props[r]))
            .collect();
        let mut all = Receptacles {
            list,
            ..Default::default()
        };
        if all.list.is_empty() {
            return all;
        }
        let away: Vec<usize> = (0..t.len())
            .filter(|&r| t.kinds[r].is_prop() && is_away(&t.props[r]))
            .collect();
        for r in away {
            // In the one with a free slot where it is.
            let found = all.list.iter().enumerate().find_map(|(i, rec)| {
                let row = t.row(rec.thing)?;
                let (p, at) = (&t.props[row], t.pos[row]);
                [slot_near(p, at, t.pos[r]), rec.free_slot()]
                    .into_iter()
                    .filter(|&s| s < rec.capacity && rec.slots.get(s).is_none_or(Option::is_none))
                    .find(|&s| (slot_at(p, at, s) - t.pos[r]).length() < 0.01)
                    .map(|s| (i, s))
            });
            if let Some((i, s)) = found {
                all.list[i].put(s, t.handle(r));
                all.inside.insert(t.handle(r), (i, s));
            }
        }
        for rec in &mut all.list {
            let filled = rec.filled();
            rec.said_full = filled > 0 && filled >= rec.capacity;
        }
        all
    }

    /// Something outside wrote to `h`.
    pub(crate) fn written(&mut self, world: &World, h: Handle) {
        if let (Some(r), Some(row)) = (
            self.list.iter_mut().find(|r| r.thing == h),
            world.things.row(h),
        ) {
            r.read(&world.things.props[row]);
        }
    }

    /// `_receptacle_in_view(category)`: the nearest one looked at, in reach,
    /// that takes it and has room.
    fn in_view(&self, w: &World, category: &str, eye: [f64; 3], ahead: [f64; 3]) -> Option<usize> {
        let mut best: Option<(usize, f64)> = None;
        for (i, r) in self.list.iter().enumerate() {
            let Some(row) = w.things.row(r.thing) else {
                continue;
            };
            let to = w.things.pos[row] - DVec3::from_array(eye);
            let far = to.length();
            if far < 1e-3
                || far > r.reach
                || best.is_some_and(|b| far >= b.1)
                || to.dot(DVec3::from_array(ahead)) / far < AIM
                || !(any(&r.accepts) || r.accepts == category)
                || w.things.disabled(row)
                || r.free_slot() >= r.capacity
            {
                continue;
            }
            best = Some((i, far));
        }
        best.map(|b| b.0)
    }

    /// What `player`'s prompt says of the receptacle they would put what
    /// they hold into.
    pub(crate) fn prompt(
        &self,
        world: &World,
        player: &crate::players::PlayerSlot,
    ) -> Option<String> {
        if self.list.is_empty() {
            return None;
        }
        let row = world.things.row(player.hands.held_thing()?)?;
        let category = category(&world.things.props[row])?;
        let (eye, ahead) = crate::pickups::view_of(&player.body);
        let i = self.in_view(world, &category, eye, ahead)?;
        let row = world.things.row(self.list[i].thing)?;
        let name = world.things.props[row]
            .get("name")
            .map_or_else(|| "shelf".to_string(), py_str);
        Some(format!("[RMB] Put away ({name})"))
    }
}

impl Pickups {
    /// Play stops: a Prop put away can be carried again as it could before
    /// (`TidySession.stop`), if what Play did is kept.
    pub(crate) fn stop_receptacles(
        &mut self,
        world: &mut World,
        log: &mut crate::writes::WriteLog,
    ) {
        for r in std::mem::take(&mut self.receptacles).list {
            for h in r.slots.into_iter().flatten() {
                Self::carried_again(world, log, h);
            }
        }
    }

    fn carried_again(world: &mut World, log: &mut crate::writes::WriteLog, h: Handle) {
        let o = ObjectRef::Thing(h);
        log.begin(world, o, false);
        if let Some(p) = world.thing_props_mut(h) {
            let tidys = p.remove(CARRIED_BEFORE_TIDY);
            if let Some(before) = p.remove(CARRIED_BEFORE).or(tidys) {
                p.insert("carry_enabled", Value::Bool(before.truthy()));
            }
        }
        log.flush_one(world, o);
    }

    /// `consume_drop(prop)`: whether the Prop about to be dropped went into
    /// a receptacle instead.
    pub(crate) fn stow(
        &mut self,
        cx: &mut Cx<'_>,
        h: Handle,
        eye: [f64; 3],
        ahead: [f64; 3],
    ) -> bool {
        if self.receptacles.is_empty() || self.receptacles.holds(h) {
            return false;
        }
        let Some(category) = cx.props(h).and_then(category) else {
            return false;
        };
        let Some(i) = self
            .receptacles
            .in_view(cx.parts.world, &category, eye, ahead)
        else {
            return false;
        };
        let (receptacle, slot) = (
            self.receptacles.list[i].thing,
            self.receptacles.list[i].free_slot(),
        );
        self.free_hands(cx, h);
        let things = &cx.parts.world.things;
        let row = things.row(receptacle).expect("in view");
        let at = slot_at(&things.props[row], things.pos[row], slot);
        let turn = things.props[row].get("rotation").cloned();
        cx.parts.writes.set_thing_pos(cx.parts.world, h, at, false);
        self.file_moved(h, at);
        if let Some(turn) = turn.filter(|t| cx.props(h).and_then(|p| p.get("rotation")) != Some(t))
        {
            cx.set(h, "rotation", turn);
        }
        let before = cx
            .props(h)
            .and_then(|p| p.get("carry_enabled"))
            .is_some_and(Value::truthy);
        cx.set(h, CARRIED_BEFORE, Value::Bool(before));
        cx.set(h, "carry_enabled", Value::Bool(false));
        cx.physics.sync_entity_position(cx.parts.world, h, false);
        Self::set_kinematic(cx, h, true);

        let r = &mut self.receptacles.list[i];
        r.put(slot, h);
        let filled = r.filled();
        let full = filled >= r.capacity && !std::mem::replace(&mut r.said_full, true);
        self.receptacles.inside.insert(h, (i, slot));
        cx.fire(h, "OnPutAway");
        cx.fire_value(receptacle, "OnObjectPlaced", &filled.to_string());
        if full {
            cx.fire(receptacle, "OnFull");
        }
        self.put_away(cx, h, &category, 1);
        true
    }

    /// A Prop's `Reset`: back where it was as Play started and as it stood,
    /// out of any hands and any receptacle. (One that rides a mover stays
    /// with it.)
    pub(crate) fn reset_prop(&mut self, cx: &mut Cx<'_>, h: Handle) {
        let Some(p) = cx.props(h) else { return };
        let rides = p.get("parent_mover").is_some_and(Value::truthy);
        let (category, away) = (category(p), is_away(p));
        // Whoever holds it lets go.
        let acting = cx.parts.players.acting_id();
        let holds = |p: &crate::players::PlayerSlot| p.hands.held == Some(ObjectRef::Thing(h));
        let holder = cx.parts.players.iter().find(|p| holds(p)).map(|p| p.id);
        if let Some(id) = holder {
            cx.parts.players.act_as_id(id);
            self.free_hands(cx, h);
            cx.parts.players.act_as_id(acting);
        }
        let was_in = self.receptacles.inside.remove(&h);
        if let Some((i, slot)) = was_in {
            self.receptacles.list[i].slots[slot] = None;
            self.receptacles.list[i].said_full = false;
        }
        if away {
            Self::carried_again(cx.parts.world, cx.parts.writes, h);
        }
        if !rides {
            self.back_home(cx, h);
        }
        if holder.is_some() || away {
            Self::set_kinematic(cx, h, false);
            if let Some(row) = cx.physics.row_of(h) {
                cx.physics.soma.wake(row, Some([0.0; 3]));
            }
        }
        if let (Some(category), Some(_)) = (category, was_in) {
            self.put_away(cx, h, &category, -1);
        }
    }

    /// The receptacle's `Reset` (`reset_receptacle`): all that is in it goes
    /// home.
    pub(crate) fn empty_receptacle(&mut self, cx: &mut Cx<'_>, receptacle: Handle) {
        let Some(r) = self.receptacles.list.iter().find(|r| r.thing == receptacle) else {
            return;
        };
        for h in r.slots.iter().flatten().copied().collect::<Vec<_>>() {
            self.reset_prop(cx, h);
        }
    }
}
