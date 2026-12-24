//! Tidy in Play (`plugins/tidy/runtime.py`): Props with a `tidy_category`,
//! dropped while the player looks at a receptacle that takes them, are put
//! into its next slot and stay there; goals count them.
//!
//! The hands are the Prop runtime's ([`Pickups`]), so this is part of it:
//! a drop asks [`Pickups::stow`] first, and the inputs come back through
//! its requests. What is stowed is on the Prop (`_tidy_previous_carry_enabled`,
//! as in Python), so a saved game brings it back.
//!
//! Deviations: a goal's category is matched whatever the case (Python looks
//! a lower-cased word up among the categories as typed, so a category with
//! a capital never counts); a prop dropped by its own `Reset` while held as
//! a body is let go of.

use crate::pickups::{Cx, Pickups};
use fio_ai::props::py_float;
use fio_json::{Map, Value};
use fio_logic::pystr::{py_float_parse, py_int_of, py_str, PyInt};
use fio_math::DVec3;
use fio_world::store::type_token;
use fio_world::{Handle, ObjectRef, World};

/// `PLACE_AIM_DOT`.
const AIM: f64 = 0.55;
/// What `carry_enabled` was before the Prop was put away.
const CARRIED_BEFORE: &str = "_tidy_previous_carry_enabled";

/// A Prop of the session's (`TidySession.objects`).
#[derive(Debug)]
struct Tidied {
    prop: Handle,
    category: String,
    /// `_prop_home_pos`: where it was as Play started.
    home: DVec3,
    /// The receptacle it is in (`receptacles` row).
    inside: Option<usize>,
}

#[derive(Debug)]
struct Receptacle {
    thing: Handle,
    /// `_fill`: how many are inside, in the order they came.
    fill: Vec<Handle>,
    said_full: bool,
}

#[derive(Debug)]
struct Goal {
    thing: Handle,
    done: bool,
}

/// `TidySession`.
#[derive(Debug, Default)]
pub struct Tidy {
    running: bool,
    objects: Vec<Tidied>,
    receptacles: Vec<Receptacle>,
    goals: Vec<Goal>,
}

/// `str(props.get(key, default)).strip().lower()`.
fn word(p: &Map, key: &str, default: &str) -> String {
    p.get(key)
        .map_or_else(|| default.to_string(), py_str)
        .trim()
        .to_lowercase()
}

fn any(word: &str) -> bool {
    matches!(word, "" | "any" | "*")
}

/// The Prop's category; none is not a Tidy object.
fn category(p: &Map) -> String {
    match p.get("tidy_category") {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_str(v).trim().to_lowercase(),
    }
}

fn on(p: &Map, key: &str, default: bool) -> bool {
    p.get(key).map_or(default, Value::truthy)
}

/// `int(value)`.
fn py_int(v: &Value) -> Option<i64> {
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

/// `TidyReceptacle.slot_world_pos(index)`.
pub fn slot_at(p: &Map, at: DVec3, index: usize) -> DVec3 {
    let cols = whole(p, "slot_cols", 6).max(1) as usize;
    let step = three(p, "slot_spacing", [28.0, 40.0, 0.0]);
    let off = three(p, "slot_offset", [0.0; 3]);
    let (col, row) = ((index % cols) as f64, (index / cols) as f64);
    let across = (col - (cols as f64 - 1.0) / 2.0) * step[0];
    DVec3::new(
        at.x + off[0] + across,
        at.y + off[1] + row * step[1],
        at.z + off[2] + row * step[2],
    )
}

/// `TidyGoal.target_count(total)`.
fn target_count(p: &Map, total: i64) -> i64 {
    let target = match p.get("target") {
        None => return total,
        Some(Value::Str(s)) if matches!(s.trim().to_lowercase().as_str(), "all" | "" | "*") => {
            return total
        }
        Some(Value::Str(s)) => py_float_parse(s)
            .filter(|v| v.is_finite())
            .map(|v| v as i64),
        Some(v) => py_int(v),
    };
    match target {
        None => total,
        Some(n) if total > 0 => n.clamp(0, total),
        Some(n) => n.max(0),
    }
}

impl Tidy {
    pub fn running(&self) -> bool {
        self.running
    }

    /// `(done, need)` of a goal (`_goal_progress`).
    fn progress(&self, p: &Map) -> (i64, i64) {
        let wanted = word(p, "category", "any");
        let mine = |o: &&Tidied| any(&wanted) || o.category == wanted;
        let total = self.objects.iter().filter(mine).count() as i64;
        let done = self
            .objects
            .iter()
            .filter(mine)
            .filter(|o| o.inside.is_some())
            .count() as i64;
        (done, target_count(p, total))
    }

    /// `hud_line()`.
    fn line(&self, w: &World) -> Option<String> {
        for g in &self.goals {
            let Some(r) = w.things.row(g.thing) else {
                continue;
            };
            let p = &w.things.props[r];
            if on(p, "show_hud", true) && !w.things.disabled(r) {
                let (done, need) = self.progress(p);
                let end = if g.done { "  — All done!" } else { "" };
                return Some(format!("Tidied: {done}/{need}{end}"));
            }
        }
        let total = self.objects.len();
        let done = self.objects.iter().filter(|o| o.inside.is_some()).count();
        (total > 0).then(|| format!("Tidied: {done}/{total}"))
    }

    /// `_receptacle_in_view(category)`: the nearest one looked at, in reach,
    /// that takes it and has room.
    fn in_view(&self, w: &World, category: &str, eye: [f64; 3], ahead: [f64; 3]) -> Option<usize> {
        let mut best: Option<(usize, f64)> = None;
        for (i, r) in self.receptacles.iter().enumerate() {
            let Some(row) = w.things.row(r.thing) else {
                continue;
            };
            let p = &w.things.props[row];
            let takes = word(p, "accepts", "any");
            if w.things.disabled(row)
                || !(any(&takes) || takes == category)
                || r.fill.len() as i64 >= whole(p, "capacity", 24)
            {
                continue;
            }
            let to = w.things.pos[row] - DVec3::from_array(eye);
            let far = to.length();
            let reach = p.get("reach").and_then(py_float).unwrap_or(140.0);
            if far < 1e-3 || far > reach || to.dot(DVec3::from_array(ahead)) / far < AIM {
                continue;
            }
            if best.is_none_or(|b| far < b.1) {
                best = Some((i, far));
            }
        }
        best.map(|b| b.0)
    }

    /// `TidySession.start()`. In a game put back from a save, what the save
    /// had put away still is.
    pub fn start(&mut self, w: &World) {
        let homes: Vec<(Handle, DVec3)> = self.objects.iter().map(|o| (o.prop, o.home)).collect();
        *self = Tidy {
            running: true,
            ..Default::default()
        };
        let t = &w.things;
        for r in 0..t.len() {
            let h = t.handle(r);
            match type_token(&t.kind[r]).as_str() {
                "tidyreceptacle" => self.receptacles.push(Receptacle {
                    thing: h,
                    fill: Vec::new(),
                    said_full: false,
                }),
                "tidygoal" => self.goals.push(Goal {
                    thing: h,
                    done: false,
                }),
                "prop" | "propphysics" => {
                    let category = category(&t.props[r]);
                    if !category.is_empty() {
                        let home = homes
                            .iter()
                            .find(|(o, _)| *o == h)
                            .map_or(t.pos[r], |o| o.1);
                        self.objects.push(Tidied {
                            prop: h,
                            category,
                            home,
                            inside: None,
                        });
                    }
                }
                _ => {}
            }
        }
        // Put away before: in the receptacle with a slot where it is.
        let mut found: Vec<(usize, usize, usize)> = Vec::new();
        for (o, obj) in self.objects.iter().enumerate() {
            let r = t.row(obj.prop).expect("just read");
            if t.props[r].get(CARRIED_BEFORE).is_none() {
                continue;
            }
            let slot = self.receptacles.iter().enumerate().find_map(|(i, rec)| {
                let row = t.row(rec.thing)?;
                let p = &t.props[row];
                let slots = whole(p, "capacity", 24).clamp(0, self.objects.len() as i64) as usize;
                (0..slots)
                    .find(|&s| (slot_at(p, t.pos[row], s) - t.pos[r]).length() < 0.01)
                    .map(|s| (i, s, o))
            });
            found.extend(slot);
        }
        found.sort_unstable();
        for (i, _, o) in found {
            self.objects[o].inside = Some(i);
            self.receptacles[i].fill.push(self.objects[o].prop);
        }
        for i in 0..self.receptacles.len() {
            let rec = &self.receptacles[i];
            let full = t
                .row(rec.thing)
                .is_some_and(|r| rec.fill.len() as i64 >= whole(&t.props[r], "capacity", 24));
            self.receptacles[i].said_full = full && !rec.fill.is_empty();
        }
        for i in 0..self.goals.len() {
            let done = t.row(self.goals[i].thing).is_some_and(|r| {
                let (done, need) = self.progress(&t.props[r]);
                need > 0 && done >= need
            });
            self.goals[i].done = done;
        }
    }
}

impl Pickups {
    /// Tidy switched off, or Play stopping: a Prop put away can be carried
    /// again as it could before (`TidySession.stop`).
    pub fn stop_tidy(&mut self, world: &mut World, log: &mut crate::writes::WriteLog) {
        for o in std::mem::take(&mut self.tidy).objects {
            Self::carried_again(world, log, o.prop);
        }
    }

    fn carried_again(world: &mut World, log: &mut crate::writes::WriteLog, h: Handle) {
        let o = ObjectRef::Thing(h);
        log.begin(world, o, false);
        if let Some(p) = world.thing_props_mut(h) {
            if let Some(before) = p.remove(CARRIED_BEFORE) {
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
        let Some(o) = self
            .tidy
            .objects
            .iter()
            .position(|o| o.prop == h && o.inside.is_none())
        else {
            return false;
        };
        let Some(i) = self
            .tidy
            .in_view(cx.parts.world, &self.tidy.objects[o].category, eye, ahead)
        else {
            return false;
        };
        let (receptacle, index) = (
            self.tidy.receptacles[i].thing,
            self.tidy.receptacles[i].fill.len(),
        );
        self.free_hands(cx, h);
        let w = &*cx.parts.world;
        let row = w.things.row(receptacle).expect("in view");
        let slot = slot_at(&w.things.props[row], w.things.pos[row], index);
        let capacity = whole(&w.things.props[row], "capacity", 24);
        cx.parts
            .writes
            .set_thing_pos(cx.parts.world, h, slot, false);
        self.file_moved(h, slot);
        let before = cx
            .props(h)
            .and_then(|p| p.get("carry_enabled"))
            .is_some_and(Value::truthy);
        cx.set(h, CARRIED_BEFORE, Value::Bool(before));
        cx.set(h, "carry_enabled", Value::Bool(false));
        cx.physics.sync_entity_position(cx.parts.world, h, false);
        Self::set_kinematic(cx, h, true);

        self.tidy.objects[o].inside = Some(i);
        self.tidy.receptacles[i].fill.push(h);
        cx.fire(h, "OnTidied");
        cx.fire_value(receptacle, "OnObjectPlaced", &(index + 1).to_string());
        if index as i64 + 1 >= capacity
            && !std::mem::replace(&mut self.tidy.receptacles[i].said_full, true)
        {
            cx.fire(receptacle, "OnFull");
        }
        self.check_goals(cx);
        true
    }

    /// `_check_goals()`.
    fn check_goals(&mut self, cx: &mut Cx<'_>) {
        for i in 0..self.tidy.goals.len() {
            let Goal { thing, done } = self.tidy.goals[i];
            let Some(p) = cx.props(thing).filter(|_| !done && !cx.is_disabled(thing)) else {
                continue;
            };
            let (count, need) = self.tidy.progress(p);
            cx.fire_value(thing, "OnProgress", &format!("{count}/{need}"));
            if need > 0 && count >= need {
                self.tidy.goals[i].done = true;
                cx.fire(thing, "OnComplete");
            }
        }
    }

    /// The Prop's `Reset` (`reset_object`): back where it was as Play
    /// started, out of its receptacle.
    pub(crate) fn tidy_reset(&mut self, cx: &mut Cx<'_>, h: Handle) {
        let Some(o) = self.tidy.objects.iter().position(|o| o.prop == h) else {
            return;
        };
        // Whoever holds it lets go.
        let acting = cx.parts.players.acting_id();
        let holds = |p: &crate::players::PlayerSlot| p.hands.held == Some(ObjectRef::Thing(h));
        if let Some(id) = cx.parts.players.iter().find(|p| holds(p)).map(|p| p.id) {
            cx.parts.players.act_as_id(id);
            self.free_hands(cx, h);
            cx.parts.players.act_as_id(acting);
        }
        if let Some(i) = self.tidy.objects[o].inside.take() {
            let r = &mut self.tidy.receptacles[i];
            r.fill.retain(|p| *p != h);
            r.said_full = false;
        }
        Self::carried_again(cx.parts.world, cx.parts.writes, h);
        let home = self.tidy.objects[o].home;
        cx.parts
            .writes
            .set_thing_pos(cx.parts.world, h, home, false);
        self.file_moved(h, home);
        cx.physics.sync_entity_position(cx.parts.world, h, false);
        Self::set_kinematic(cx, h, false);
        if let Some(row) = cx.physics.row_of(h) {
            cx.physics.soma.wake(row, Some([0.0; 3]));
        }
        self.check_goals(cx);
    }

    /// The receptacle's `Reset` (`reset_receptacle`).
    pub(crate) fn tidy_empty(&mut self, cx: &mut Cx<'_>, receptacle: Handle) {
        let Some(i) = self
            .tidy
            .receptacles
            .iter()
            .position(|r| r.thing == receptacle)
        else {
            return;
        };
        for h in self.tidy.receptacles[i].fill.clone() {
            self.tidy_reset(cx, h);
        }
        self.tidy.receptacles[i].said_full = false;
        self.check_goals(cx);
    }

    /// The tick (`TidySession.tick`), after the triggers: what `player`'s
    /// prompt line is to say, if anything of Tidy's; `claimed`: something else is
    /// on it, which only putting away takes the place of.
    pub fn tidy_line(
        &self,
        world: &World,
        player: &crate::players::PlayerSlot,
        claimed: bool,
    ) -> Option<String> {
        if !self.tidy.running {
            return None;
        }
        if let Some(o) = player
            .hands
            .held_thing()
            .and_then(|h| self.tidy.objects.iter().find(|o| o.prop == h))
        {
            let (eye, ahead) = crate::pickups::view_of(&player.body);
            if let Some(i) = self.tidy.in_view(world, &o.category, eye, ahead) {
                let row = world.things.row(self.tidy.receptacles[i].thing)?;
                let name = world.things.props[row]
                    .get("name")
                    .map_or_else(|| "shelf".to_string(), py_str);
                return Some(format!("[RMB] Put away ({name})"));
            }
        }
        if claimed {
            None
        } else {
            self.tidy.line(world)
        }
    }
}
