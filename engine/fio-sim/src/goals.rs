//! Goals: how much of something a player is to do, and how much is done.
//!
//! A goal counts one of two things (`counts`): what its inputs say (`Add`,
//! `Subtract`, `SetCount`: anything a map's wires or a game's code can tell
//! of), or the Props of its `category` that are in receptacles
//! ([`crate::receptacles`]). It fires `OnProgress` as the count changes and
//! `OnComplete` once as it reaches its `target`; if it names an achievement,
//! that is given then ([`Achievement`], which the application shows and
//! keeps).
//!
//! What a goal has counted and whether it is done are on the goal
//! ([`COUNT`], [`DONE`]), so a saved game has them. The line on the screen
//! is made as something changes, not each tick; no Prop is counted twice.

use crate::pickups::{Cx, Pickups};
use crate::receptacles::{any, category, py_int, word};
use fio_json::{Map, Value};
use fio_logic::pystr::{py_float_parse, py_str};
use fio_world::{Handle, Kind, World};
use std::collections::HashSet;

/// What the inputs have counted, and whether the target was reached.
const COUNT: &str = "_goal_count";
const DONE: &str = "_goal_done";

/// How long a goal that is done stays on the screen, in seconds.
pub const DONE_SHOWN: f64 = 6.0;

/// The most a goal counts to.
const MOST: i64 = 1_000_000_000;

/// What an achievement's name and its text may be long, in characters.
const NAME_LONG: usize = 60;
const TEXT_LONG: usize = 160;
/// The most the application may be behind in taking them.
const WAITING: usize = 64;

/// Given as a goal is reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Achievement {
    pub name: String,
    pub text: String,
}

/// What a goal's input asks of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalAsk {
    Add(i64),
    SetCount(i64),
    /// None: all there are.
    SetTarget(Option<i64>),
    Reset,
    /// It was switched on or off.
    Look,
}

impl GoalAsk {
    /// The input `input` (lower case) with its parameter; none if it says
    /// nothing a goal can take.
    pub fn of(input: &str, param: &str) -> Option<GoalAsk> {
        let param = param.trim();
        let number = || {
            py_float_parse(param)
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(-MOST as f64, MOST as f64) as i64)
        };
        let by = || if param.is_empty() { Some(1) } else { number() };
        Some(match input {
            "add" => GoalAsk::Add(by()?),
            "subtract" => GoalAsk::Add(-by()?),
            "setcount" => GoalAsk::SetCount(number()?),
            "settarget" if any(&param.to_lowercase()) || param.eq_ignore_ascii_case("all") => {
                GoalAsk::SetTarget(None)
            }
            "settarget" => GoalAsk::SetTarget(Some(number()?)),
            "reset" => GoalAsk::Reset,
            _ => return None,
        })
    }
}

#[derive(Debug)]
struct Goal {
    thing: Handle,
    /// What it counts: these Props put away, or its inputs.
    put_away: Option<String>,
    /// How many such Props there are, and how many are put away.
    total: i64,
    stowed: i64,
    /// What its inputs have counted.
    added: i64,
    /// None: all there are.
    target: Option<i64>,
    done: bool,
    /// When its line leaves the screen, once it is done: not known until the
    /// next tick says what the time is.
    leaves: Option<f64>,
    show: bool,
    label: String,
}

/// `TidyGoal.target_count`: the number asked for; none for all.
fn target_of(p: &Map) -> Option<i64> {
    let n = match p.get("target")? {
        Value::Str(s) => py_float_parse(s)
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.0, MOST as f64) as i64),
        v => py_int(v),
    };
    n.map(|n| n.clamp(0, MOST))
}

impl Goal {
    fn of(thing: Handle, p: &Map) -> Goal {
        let mut g = Goal {
            thing,
            put_away: None,
            total: 0,
            stowed: 0,
            added: p
                .get(COUNT)
                .and_then(py_int)
                .unwrap_or(0)
                .clamp(-MOST, MOST),
            target: None,
            done: p.get(DONE).is_some_and(Value::truthy),
            leaves: None,
            show: false,
            label: String::new(),
        };
        if g.done {
            // Its line had its time.
            g.leaves = Some(f64::NEG_INFINITY);
        }
        g.read(p);
        g
    }

    fn read(&mut self, p: &Map) {
        self.put_away =
            (word(p, "counts", "inputs") == "put_away").then(|| word(p, "category", "any"));
        self.target = target_of(p);
        self.show = p.get("show_hud").is_none_or(Value::truthy);
        let label = p.get("label").map(py_str).unwrap_or_default();
        self.label = match (label.trim(), &self.put_away) {
            ("", Some(_)) => "Put away".into(),
            ("", None) => "Goal".into(),
            (l, _) => l.chars().take(NAME_LONG).collect(),
        };
    }

    fn takes(&self, category: &str) -> bool {
        self.put_away
            .as_ref()
            .is_some_and(|c| any(c) || c == category)
    }

    fn count(&self) -> i64 {
        (self.stowed + self.added).max(0)
    }

    /// How many are needed; none: there is no such number (its inputs count,
    /// and it is to have "all").
    fn need(&self) -> Option<i64> {
        match (&self.put_away, self.target) {
            (Some(_), None) => Some(self.total),
            (Some(_), Some(n)) if self.total > 0 => Some(n.min(self.total)),
            (_, n) => n,
        }
    }

    /// `done/needed`.
    fn progress(&self) -> String {
        match self.need() {
            Some(need) => format!("{}/{need}", self.count()),
            None => self.count().to_string(),
        }
    }

    fn reached(&self) -> bool {
        self.need().is_some_and(|n| n > 0 && self.count() >= n)
    }
}

/// The session's goals.
#[derive(Debug, Default)]
pub struct Goals {
    list: Vec<Goal>,
    /// The Props the goals know of, if any counts those put away.
    known: HashSet<Handle>,
    /// What the screen says; `stale` as a goal has changed since, and in any
    /// case at `until`.
    line: String,
    stale: bool,
    until: f64,
    /// How often the line was made (tests).
    pub made: u64,
}

impl Goals {
    fn of(world: &World, put_away: impl Fn(Handle) -> bool) -> Goals {
        let t = &world.things;
        let list: Vec<Goal> = (0..t.len())
            .filter(|&r| t.kinds[r] == Kind::Goal)
            .map(|r| Goal::of(t.handle(r), &t.props[r]))
            .collect();
        let mut goals = Goals {
            list,
            stale: true,
            until: f64::INFINITY,
            ..Default::default()
        };
        if goals.list.iter().any(|g| g.put_away.is_some()) {
            for r in (0..t.len()).filter(|&r| t.kinds[r].is_prop()) {
                if let Some(category) = category(&t.props[r]) {
                    goals.knows(t.handle(r), &category);
                    if put_away(t.handle(r)) {
                        goals
                            .list
                            .iter_mut()
                            .filter(|g| g.takes(&category))
                            .for_each(|g| g.stowed += 1);
                    }
                }
            }
        }
        goals
    }

    /// There is a Prop `h`, of this category.
    fn knows(&mut self, h: Handle, category: &str) {
        if self.known.insert(h) {
            self.list
                .iter_mut()
                .filter(|g| g.takes(category))
                .for_each(|g| g.total += 1);
        }
    }

    /// Something outside wrote to `h`.
    pub(crate) fn written(&mut self, world: &World, h: Handle) {
        if let (Some(g), Some(row)) = (
            self.list.iter_mut().find(|g| g.thing == h),
            world.things.row(h),
        ) {
            g.read(&world.things.props[row]);
            self.stale = true;
        }
    }

    /// What the screen says at `now`, if anything: the goals that say so and
    /// are on; one that is done, for [`DONE_SHOWN`] more.
    pub fn line(&mut self, world: &World, now: f64) -> &str {
        if self.stale || now >= self.until {
            self.make(world, now);
        }
        &self.line
    }

    fn make(&mut self, world: &World, now: f64) {
        (self.stale, self.until) = (false, f64::INFINITY);
        self.made += 1;
        self.line.clear();
        for g in &mut self.list {
            let leaves = g.done.then(|| *g.leaves.get_or_insert(now + DONE_SHOWN));
            let on = world
                .things
                .row(g.thing)
                .is_some_and(|r| !world.things.disabled(r));
            if !g.show || !on || leaves.is_some_and(|at| now >= at) {
                continue;
            }
            if !self.line.is_empty() {
                self.line.push_str("   ");
            }
            if let Some(at) = leaves {
                // (As it was reached: what is taken out since is no matter.)
                let need = g.need().unwrap_or(0);
                self.line
                    .push_str(&format!("{}: {need}/{need}  — All done!", g.label));
                self.until = self.until.min(at);
            } else {
                self.line
                    .push_str(&format!("{}: {}", g.label, g.progress()));
            }
        }
    }
}

impl Pickups {
    /// Play starts: the receptacles and the goals, with nothing counted yet
    /// but what is put away.
    pub(crate) fn start_goals(&mut self, world: &mut World, log: &mut crate::writes::WriteLog) {
        Self::forget_goals(world, log);
        self.resume_goals(world);
    }

    /// What the goals had counted is no longer on them: Play starts, or it
    /// stops and what it did is kept.
    pub(crate) fn forget_goals(world: &mut World, log: &mut crate::writes::WriteLog) {
        let t = &world.things;
        let again: Vec<Handle> = (0..t.len())
            .filter(|&r| {
                t.kinds[r] == Kind::Goal
                    && (t.props[r].contains_key(COUNT) || t.props[r].contains_key(DONE))
            })
            .map(|r| t.handle(r))
            .collect();
        for h in again {
            let o = fio_world::ObjectRef::Thing(h);
            log.begin(world, o, false);
            if let Some(p) = world.thing_props_mut(h) {
                p.remove(COUNT);
                p.remove(DONE);
            }
            log.flush_one(world, o);
        }
    }

    /// The same, as the world has them: a saved game was put back.
    pub(crate) fn resume_goals(&mut self, world: &World) {
        self.receptacles = crate::receptacles::Receptacles::of(world);
        self.goals = Goals::of(world, |h| self.receptacles.holds(h));
    }

    /// The Prop `h`, of this category, was put away (`by` 1), or is no
    /// longer (-1).
    pub(crate) fn put_away(&mut self, cx: &mut Cx<'_>, h: Handle, category: &str, by: i64) {
        self.goals.knows(h, category);
        for i in 0..self.goals.list.len() {
            if self.goals.list[i].takes(category) {
                self.goals.list[i].stowed += by;
                self.goal_moved(cx, i);
            }
        }
    }

    /// The count of goal `i` changed.
    fn goal_moved(&mut self, cx: &mut Cx<'_>, i: usize) {
        self.goals.stale = true;
        let g = &self.goals.list[i];
        if !g.done && !cx.is_disabled(g.thing) {
            cx.fire_value(g.thing, "OnProgress", &g.progress());
            self.check_goal(cx, i);
        }
    }

    /// Whether goal `i` is reached now.
    fn check_goal(&mut self, cx: &mut Cx<'_>, i: usize) {
        let g = &mut self.goals.list[i];
        if g.done || !g.reached() || cx.is_disabled(g.thing) {
            return;
        }
        g.done = true;
        let h = g.thing;
        cx.set(h, DONE, Value::Bool(true));
        let said = |key: &str, long: usize| -> String {
            let text = cx
                .props(h)
                .and_then(|p| p.get(key))
                .map(py_str)
                .unwrap_or_default();
            text.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(long)
                .collect()
        };
        let given = Achievement {
            name: said("achievement", NAME_LONG),
            text: said("achievement_text", TEXT_LONG),
        };
        let waiting = &mut cx.gameplay.state.achievements;
        if !given.name.is_empty() && waiting.len() < WAITING {
            waiting.push(given);
        }
        cx.fire(h, "OnComplete");
    }

    /// A goal's input. One that is off or done takes none but `Reset`.
    pub(crate) fn ask_goal(&mut self, cx: &mut Cx<'_>, h: Handle, ask: GoalAsk) {
        let Some(i) = self.goals.list.iter().position(|g| g.thing == h) else {
            return;
        };
        let off = cx.is_disabled(h);
        let g = &mut self.goals.list[i];
        let before = (g.count(), g.need());
        let counts = match ask {
            GoalAsk::Look => {
                self.goals.stale = true;
                self.check_goal(cx, i);
                return;
            }
            GoalAsk::Reset => {
                (g.done, g.leaves) = (false, None);
                cx.set(h, DONE, Value::Bool(false));
                Some(0)
            }
            _ if off || g.done => return,
            GoalAsk::Add(by) => Some(g.count() + by - g.stowed),
            GoalAsk::SetCount(n) => Some(n - g.stowed),
            GoalAsk::SetTarget(n) => {
                g.target = n.map(|n| n.clamp(0, MOST));
                let text = g
                    .target
                    .map_or_else(|| "all".to_string(), |n| n.to_string());
                cx.set(h, "target", Value::Str(text));
                None
            }
        };
        let g = &mut self.goals.list[i];
        if let Some(n) = counts {
            // Never fewer than none.
            g.added = n.clamp(-g.stowed, MOST);
            cx.set(h, COUNT, Value::Int(g.added));
        }
        self.goals.stale = true;
        if (g.count(), g.need()) == before {
            return;
        }
        if ask == GoalAsk::Reset {
            if !off {
                cx.fire_value(h, "OnProgress", &self.goals.list[i].progress());
            }
        } else {
            self.goal_moved(cx, i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_input_says() {
        use GoalAsk::*;
        for (input, param, says) in [
            ("add", "", Some(Add(1))),
            ("add", " 5 ", Some(Add(5))),
            ("add", "2.9", Some(Add(2))),
            ("add", "five", None),
            ("add", "nan", None),
            ("add", "1e300", Some(Add(MOST))),
            ("subtract", "", Some(Add(-1))),
            ("setcount", "7", Some(SetCount(7))),
            ("setcount", "", None),
            ("settarget", "ALL", Some(SetTarget(None))),
            ("settarget", "12", Some(SetTarget(Some(12)))),
            ("settarget", "some", None),
            ("reset", "", Some(Reset)),
            ("explode", "", None),
        ] {
            assert_eq!(GoalAsk::of(input, param), says, "{input} {param:?}");
        }
    }
}
