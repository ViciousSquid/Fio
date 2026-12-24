//! `engine/logic_timing.py`: logic_timer countdowns and light FadeIn/FadeOut.
//!
//! The state lives in [`LogicTiming`] (owned by the [`IoManager`] as
//! `io.timing`); the per-tick functions are `IoManager` methods because a
//! firing timer or a finished fade fires outputs.

use std::collections::HashMap;

use fio_json::{Map, Value};

use crate::manager::{EntityRef, IoHost, IoManager};
use crate::pystr::{py_float_of, py_str};

/// One timer's countdown (`new_timer_state`).
#[derive(Clone, Debug, PartialEq)]
pub struct TimerState {
    pub remaining: f64,
    pub interval: f64,
    pub elapsed: f64,
    pub last_fire: f64,
    /// Identity of this state object (the Python compares dicts by `is`).
    serial: u64,
}

impl TimerState {
    /// The savegame dict (`remaining, interval, elapsed, last_fire`).
    pub fn to_map(&self) -> Map {
        let mut m = Map::new();
        m.insert("remaining", Value::Float(self.remaining));
        m.insert("interval", Value::Float(self.interval));
        m.insert("elapsed", Value::Float(self.elapsed));
        m.insert("last_fire", Value::Float(self.last_fire));
        m
    }
}

/// One light fade in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct LightFade {
    pub entity: EntityRef,
    pub from: f64,
    pub to: f64,
    pub elapsed: f64,
    pub duration: f64,
    pub end_off: bool,
    serial: u64,
}

impl LightFade {
    /// A fade as a save describes it.
    pub fn saved(
        entity: EntityRef,
        from: f64,
        to: f64,
        elapsed: f64,
        duration: f64,
        end_off: bool,
    ) -> Self {
        LightFade {
            entity,
            from,
            to,
            elapsed,
            duration,
            end_off,
            serial: 0,
        }
    }
}

/// The countdowns, by key: each has a place it keeps for as long as it is.
#[derive(Clone, Debug, Default)]
struct States {
    places: Vec<Place>,
    free: Vec<u32>,
    by_key: HashMap<String, u32>,
    came: u64,
}

#[derive(Clone, Debug, Default)]
struct Place {
    /// How many have had this place before.
    turn: u32,
    /// The number it came as: they are told of in that order.
    came: u64,
    of: Option<(String, TimerState)>,
}

/// Where a countdown is, for as long as the same one is there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct At {
    place: u32,
    turn: u32,
}

impl States {
    fn at(&self, key: &str) -> Option<At> {
        let place = *self.by_key.get(key)?;
        let turn = self.places[place as usize].turn;
        Some(At { place, turn })
    }

    fn get(&mut self, at: At) -> Option<&mut TimerState> {
        let place = self.places.get_mut(at.place as usize);
        let place = place.filter(|p| p.turn == at.turn)?;
        place.of.as_mut().map(|(_, s)| s)
    }

    fn set(&mut self, key: &str, state: TimerState) -> At {
        if let Some(at) = self.at(key) {
            if let Some(s) = self.get(at) {
                *s = state;
            }
            return at;
        }
        let place = self.free.pop().unwrap_or_else(|| {
            self.places.push(Place::default());
            self.places.len() as u32 - 1
        });
        self.came += 1;
        let p = &mut self.places[place as usize];
        (p.came, p.of) = (self.came, Some((key.to_string(), state)));
        self.by_key.insert(key.to_string(), place);
        At {
            place,
            turn: p.turn,
        }
    }

    fn remove(&mut self, key: &str) -> Option<TimerState> {
        let place = self.by_key.remove(key)?;
        let p = &mut self.places[place as usize];
        p.turn = p.turn.wrapping_add(1);
        self.free.push(place);
        p.of.take().map(|(_, s)| s)
    }

    fn in_order(&self) -> Vec<&(String, TimerState)> {
        let mut all: Vec<_> = self
            .places
            .iter()
            .filter_map(|p| Some((p.came, p.of.as_ref()?)))
            .collect();
        all.sort_unstable_by_key(|(came, _)| *came);
        all.into_iter().map(|(_, s)| s).collect()
    }
}

/// What a tick needs of a logic_timer, read from its record when that is
/// written and not before.
#[derive(Clone, Debug, Default, PartialEq)]
struct TimerRow {
    /// `timer_enabled`.
    enabled: bool,
    /// `show_on_screen`.
    shown: bool,
    key: String,
    at: Option<At>,
}

impl TimerRow {
    fn read(props: Option<&Map>) -> TimerRow {
        props.map_or_else(TimerRow::default, |p| TimerRow {
            enabled: truthy(p, "timer_enabled"),
            shown: truthy(p, "show_on_screen"),
            key: timer_key(p),
            at: None,
        })
    }
}

/// The logic_timers, in the order they are given, and which of them run.
#[derive(Clone, Debug, Default)]
struct TimerRows {
    /// The rows are those of the timers last given.
    listed: bool,
    rows: Vec<TimerRow>,
    of: HashMap<EntityRef, u32>,
    /// The rows with `enabled`, ascending: a tick goes over these alone.
    running: Vec<u32>,
    /// Scratch.
    written: Vec<EntityRef>,
}

impl TimerRows {
    fn put(&mut self, row: u32, new: TimerRow) {
        match (self.running.binary_search(&row), new.enabled) {
            (Err(at), true) => self.running.insert(at, row),
            (Ok(at), false) => {
                self.running.remove(at);
            }
            _ => {}
        }
        self.rows[row as usize] = new;
    }
}

/// `LogicTiming`'s state.
#[derive(Clone, Debug, Default)]
pub struct LogicTiming {
    /// Timer key -> countdown, insertion ordered.
    timer_states: States,
    timers: TimerRows,
    /// Entity -> fade, insertion ordered.
    light_fades: Vec<(EntityRef, LightFade)>,
    /// `entity._fade_nominal`: the intensity a light fades up to.
    fade_nominal: Vec<(EntityRef, f64)>,
    serial: u64,
}

/// Python `max(a, b)`: `a` unless `b > a` (so `max(0.01, nan)` is `0.01`).
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `LogicTiming.timer_key(thing)`: its id, else its name.
pub fn timer_key(props: &Map) -> String {
    match props.get("id") {
        Some(v) if v.truthy() => py_str(v),
        _ => match props.get("name") {
            None | Some(Value::Null) => String::new(),
            Some(v) => py_str(v),
        },
    }
}

/// `max(0.01, float(props.get('interval', 1.0)))`, `1.0` when unreadable.
pub fn timer_interval(props: &Map) -> f64 {
    match props.get("interval") {
        None => 1.0,
        Some(v) => match py_float_of(v) {
            Some(f) => py_max(0.01, f),
            None => 1.0,
        },
    }
}

fn truthy(props: &Map, key: &str) -> bool {
    props.get(key).map(Value::truthy).unwrap_or(false)
}

impl LogicTiming {
    fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    /// `new_timer_state(interval)`.
    pub fn new_timer_state(&mut self, interval: f64) -> TimerState {
        TimerState {
            remaining: interval,
            interval,
            elapsed: 0.0,
            last_fire: -1.0,
            serial: self.next_serial(),
        }
    }

    pub fn timer_state(&self, key: &str) -> Option<&TimerState> {
        let at = self.timer_states.at(key)?;
        self.timer_states.places[at.place as usize]
            .of
            .as_ref()
            .map(|(_, s)| s)
    }
    /// The keys, in the order their countdowns began.
    pub fn timer_keys(&self) -> impl Iterator<Item = &str> {
        self.timer_states
            .in_order()
            .into_iter()
            .map(|(k, _)| k.as_str())
    }
    pub fn set_timer_state(&mut self, key: &str, state: TimerState) {
        self.timer_states.set(key, state);
    }
    pub fn remove_timer_state(&mut self, key: &str) -> Option<TimerState> {
        self.timer_states.remove(key)
    }
    /// Other timers may be given from now on: every one is read again.
    pub fn relist_timers(&mut self) {
        self.timers.listed = false;
    }
    /// `new_timer_state` with a save's values.
    pub fn saved_timer_state(&mut self, saved: &Map) -> TimerState {
        let number = |key: &str, default: f64| {
            saved
                .get(key)
                .and_then(py_float_of)
                .filter(|v| v.is_finite())
                .unwrap_or(default)
        };
        let interval = number("interval", 1.0);
        TimerState {
            remaining: number("remaining", interval),
            interval,
            elapsed: number("elapsed", 0.0),
            last_fire: number("last_fire", -1.0),
            serial: self.next_serial(),
        }
    }

    /// The fades running, and the intensity each light fades up to, for a
    /// save (Rust-only: Python forgets both, leaving a light part way).
    pub fn light_fades(&self) -> impl Iterator<Item = &LightFade> {
        self.light_fades.iter().map(|(_, f)| f)
    }
    pub fn fade_nominals(&self) -> &[(EntityRef, f64)] {
        &self.fade_nominal
    }
    /// The fades and nominal intensities of a save, and no others.
    pub fn restore_fades(&mut self, fades: Vec<LightFade>, nominal: Vec<(EntityRef, f64)>) {
        self.light_fades.clear();
        for mut fade in fades {
            fade.serial = self.next_serial();
            self.light_fades.push((fade.entity, fade));
        }
        self.fade_nominal = nominal;
    }
    pub fn clear_timers(&mut self) {
        // (No row may take a new countdown for the one it had.)
        for key in self.timer_states.by_key.keys().cloned().collect::<Vec<_>>() {
            self.timer_states.remove(&key);
        }
    }

    /// `arm_timer(thing)`: start or restart from the full interval.
    pub fn arm_timer(&mut self, props: &Map) {
        let interval = timer_interval(props);
        let state = self.new_timer_state(interval);
        self.set_timer_state(&timer_key(props), state);
    }

    pub fn light_fade(&self, e: EntityRef) -> Option<&LightFade> {
        self.light_fades
            .iter()
            .find(|(k, _)| *k == e)
            .map(|(_, v)| v)
    }
    pub fn light_fade_count(&self) -> usize {
        self.light_fades.len()
    }

    /// `_light_nominal_intensity(entity)`: captured once per entity.
    /// `Err` where `float(intensity)` raises.
    pub fn light_nominal_intensity(&mut self, e: EntityRef, props: &Map) -> Result<f64, String> {
        if let Some((_, n)) = self.fade_nominal.iter().find(|(k, _)| *k == e) {
            return Ok(*n);
        }
        let cur = match props.get("intensity") {
            None => 1.0,
            Some(v) => py_float_of(v).ok_or_else(|| format!("bad intensity {:?}", v))?,
        };
        let nominal = if cur > 0.0 { cur } else { 1.0 };
        self.fade_nominal.push((e, nominal));
        Ok(nominal)
    }
}

/// The `duration` argument of `start_light_fade`: the I/O parameter, or
/// the float `1.0` the handlers substitute for a blank one.
#[derive(Clone, Copy, Debug)]
pub enum FadeDuration<'a> {
    Text(&'a str),
    Seconds(f64),
}

impl IoManager {
    /// `LogicTiming.start_light_fade(entity, target, duration, end_off)`.
    pub fn start_light_fade(
        &mut self,
        host: &mut dyn IoHost,
        e: EntityRef,
        target: f64,
        duration: FadeDuration<'_>,
        end_off: bool,
    ) -> Result<(), String> {
        let duration = match duration {
            FadeDuration::Seconds(s) => py_max(0.0, s),
            FadeDuration::Text(t) => match crate::pystr::py_float_parse(t) {
                Some(f) => py_max(0.0, f),
                None => 1.0,
            },
        };
        let start = match host.props(e).and_then(|p| p.get("intensity")) {
            None => 0.0,
            Some(v) => py_float_of(v).ok_or_else(|| format!("bad intensity {:?}", v))?,
        };
        if duration <= 0.0 {
            if let Some(p) = host.props_mut(e) {
                p.insert("intensity", Value::Float(target));
                p.insert(
                    "state",
                    Value::Str(if end_off { "off" } else { "on" }.into()),
                );
            }
            self.timing.light_fades.retain(|(k, _)| *k != e);
            return Ok(());
        }
        let serial = self.timing.next_serial();
        let fade = LightFade {
            entity: e,
            from: start,
            to: target,
            elapsed: 0.0,
            duration,
            end_off,
            serial,
        };
        match self.timing.light_fades.iter_mut().find(|(k, _)| *k == e) {
            Some(slot) => slot.1 = fade,
            None => self.timing.light_fades.push((e, fade)),
        }
        Ok(())
    }

    /// `init_logic_timers()`: arm every timer whose `start_on` is set.
    pub fn init_logic_timers(&mut self, host: &mut dyn IoHost, timer_things: &[EntityRef]) {
        for &t in timer_things {
            let Some(props) = host.props(t) else { continue };
            if !truthy(props, "start_on") {
                continue;
            }
            let interval = timer_interval(props);
            let key = timer_key(props);
            if let Some(p) = host.props_mut(t) {
                p.insert("timer_enabled", Value::Bool(true));
            }
            let state = self.timing.new_timer_state(interval);
            self.timing.set_timer_state(&key, state);
        }
    }

    /// The rows of the timers written since the last call read again: all of
    /// them where the host cannot say which.
    fn read_timers(&mut self, host: &mut dyn IoHost, timer_things: &[EntityRef]) {
        let t = &mut self.timing;
        let mut written = std::mem::take(&mut t.timers.written);
        written.clear();
        let told = host.written_timers(&mut written);
        if told && t.timers.listed {
            for e in &written {
                if let Some(&row) = t.timers.of.get(e) {
                    fio_prof::tally::rows(1);
                    t.timers.put(row, TimerRow::read(host.props(*e)));
                }
            }
        } else {
            fio_prof::tally::rows(timer_things.len());
            let rows = timer_things.iter().map(|&e| TimerRow::read(host.props(e)));
            t.timers.rows = rows.collect();
            t.timers.of = timer_things.iter().zip(0..).map(|(&e, r)| (e, r)).collect();
            let on = |r: &u32| t.timers.rows[*r as usize].enabled;
            t.timers.running = (0..timer_things.len() as u32).filter(on).collect();
            t.timers.listed = true;
        }
        t.timers.written = written;
    }

    /// In debug builds: the rows against the records.
    pub fn check_timers(&self, host: &dyn IoHost, timer_things: &[EntityRef]) {
        if !cfg!(debug_assertions) || !self.timing.timers.listed {
            return;
        }
        fio_prof::tally::aside(|| {
            for (e, row) in timer_things.iter().zip(&self.timing.timers.rows) {
                let now = TimerRow {
                    at: row.at,
                    ..TimerRow::read(host.props(*e))
                };
                assert_eq!(*row, now, "a timer was written and its row not told");
            }
        });
    }

    /// `update_logic_timers(delta)`: only the timers that run are gone over.
    /// `timer_things`: the same as the last time, unless
    /// [`LogicTiming::relist_timers`] was told.
    pub fn update_logic_timers(
        &mut self,
        host: &mut dyn IoHost,
        timer_things: &[EntityRef],
        delta: f64,
    ) {
        self.read_timers(host, timer_things);
        let mut from = 0;
        // (What a timer sets off may start or stop those after it.)
        while let Some(&row) = {
            let running = &self.timing.timers.running;
            running.get(running.partition_point(|&r| r < from))
        } {
            from = row + 1;
            let t = &mut self.timing;
            fio_prof::tally::rows(1);
            let r = &t.timers.rows[row as usize];
            let e = timer_things[row as usize];
            let known = r.at.filter(|&at| t.timer_states.get(at).is_some());
            let at = known
                .or_else(|| t.timer_states.at(&r.key))
                .unwrap_or_else(|| {
                    let interval = host.props(e).map_or(1.0, timer_interval);
                    t.serial += 1;
                    let state = TimerState {
                        remaining: interval,
                        interval,
                        elapsed: 0.0,
                        last_fire: -1.0,
                        serial: t.serial,
                    };
                    t.timer_states.set(&r.key, state)
                });
            t.timers.rows[row as usize].at = Some(at);
            let Some(st) = t.timer_states.get(at) else {
                continue;
            };
            st.remaining -= delta;
            st.elapsed += delta;
            if st.remaining > 0.0 {
                continue;
            }
            st.last_fire = st.elapsed;
            let serial = st.serial;
            let interval = st.interval;
            let key = t.timers.rows[row as usize].key.clone();

            self.fire_output(host, e, "OnTimer", None, None);

            let one_shot = host
                .props(e)
                .map(|p| truthy(p, "one_shot"))
                .unwrap_or(false);
            if one_shot {
                if let Some(p) = host.props_mut(e) {
                    p.insert("timer_enabled", Value::Bool(false));
                }
                self.timing.remove_timer_state(&key);
                self.fire_output(host, e, "OnFinished", None, None);
            } else if let Some(st) = self
                .timing
                .timer_states
                .at(&key)
                .and_then(|at| self.timing.timer_states.get(at))
            {
                // The Python resets the dict it was holding; if a handler
                // re-armed the timer meanwhile, that is a detached object.
                if st.serial == serial {
                    st.remaining = interval;
                }
            }
            self.read_timers(host, timer_things);
        }
    }

    /// `update_light_fades(delta)`.
    pub fn update_light_fades(&mut self, host: &mut dyn IoHost, delta: f64) {
        if self.timing.light_fades.is_empty() {
            return;
        }
        let mut finished: Vec<(EntityRef, LightFade)> = Vec::new();
        for (key, fade) in &mut self.timing.light_fades {
            fade.elapsed += delta;
            let t = if fade.duration <= 0.0 {
                1.0
            } else {
                (fade.elapsed / fade.duration).min(1.0)
            };
            let entity = fade.entity;
            if let Some(p) = host.props_mut(entity) {
                p.insert(
                    "intensity",
                    Value::Float(fade.from + (fade.to - fade.from) * t),
                );
            }
            host.touch(entity);
            if t >= 1.0 {
                if let Some(p) = host.props_mut(entity) {
                    p.insert("intensity", Value::Float(fade.to));
                    if fade.end_off {
                        p.insert("state", Value::Str("off".into()));
                    }
                }
                finished.push((*key, fade.clone()));
            }
        }
        for (key, state) in &finished {
            self.timing
                .light_fades
                .retain(|(k, f)| !(*k == *key && f.serial == state.serial));
        }
        for (_, state) in finished {
            if state.end_off {
                self.fire_output(host, state.entity, "OnTurnedOff", None, None);
            }
        }
    }

    /// [`Self::screen_timer`] from the timers' rows, where no timer has been
    /// written since the last tick (`props` is asked of the one shown alone).
    pub fn screen_timer_shown<'a>(
        &self,
        props: impl Fn(EntityRef) -> Option<&'a Map>,
        timer_things: &[EntityRef],
    ) -> Option<(f64, f64, String)> {
        let t = &self.timing;
        if !t.timers.listed {
            return self.screen_timer_by(props, timer_things);
        }
        let mut shown = t
            .timers
            .running
            .iter()
            .filter(|&&r| t.timers.rows[r as usize].shown);
        // (One without a countdown is passed over.)
        shown.find_map(|&r| self.screen_timer_by(&props, &[timer_things[r as usize]]))
    }

    /// `screen_timer()`: `(elapsed, last_fire, text)` of the first running
    /// timer with `show_on_screen`.
    pub fn screen_timer(
        &self,
        host: &dyn IoHost,
        timer_things: &[EntityRef],
    ) -> Option<(f64, f64, String)> {
        self.screen_timer_by(|t| host.props(t), timer_things)
    }

    /// [`Self::screen_timer`] with the timers' properties read by `props`
    /// (no host needed: the HUD reads it between ticks).
    pub fn screen_timer_by<'a>(
        &self,
        props: impl Fn(EntityRef) -> Option<&'a Map>,
        timer_things: &[EntityRef],
    ) -> Option<(f64, f64, String)> {
        for &t in timer_things {
            let Some(props) = props(t) else { continue };
            if !truthy(props, "show_on_screen") || !truthy(props, "timer_enabled") {
                continue;
            }
            let Some(state) = self.timing.timer_state(&timer_key(props)) else {
                continue;
            };
            let text = match props.get("screen_text") {
                Some(v) if v.truthy() => py_str(v),
                _ => String::new(),
            };
            return Some((state.elapsed, state.last_fire, text));
        }
        None
    }
}
