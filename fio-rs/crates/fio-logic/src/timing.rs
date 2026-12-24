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

/// `LogicTiming`'s state.
#[derive(Clone, Debug, Default)]
pub struct LogicTiming {
    /// Timer key -> countdown, insertion ordered.
    timer_states: Vec<(String, TimerState)>,
    /// Where in it each key is.
    timer_places: HashMap<String, usize>,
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

/// Whether it counts down (`timer_enabled`).
pub fn timer_runs(props: &Map) -> bool {
    truthy(props, "timer_enabled")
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
        fio_prof::tally::lookup();
        let i = *self.timer_places.get(key)?;
        Some(&self.timer_states[i].1)
    }
    fn timer_state_mut(&mut self, key: &str) -> Option<&mut TimerState> {
        fio_prof::tally::lookup();
        let i = *self.timer_places.get(key)?;
        Some(&mut self.timer_states[i].1)
    }
    pub fn timer_keys(&self) -> impl Iterator<Item = &str> {
        self.timer_states.iter().map(|(k, _)| k.as_str())
    }
    pub fn set_timer_state(&mut self, key: &str, state: TimerState) {
        match self.timer_state_mut(key) {
            Some(slot) => *slot = state,
            None => {
                let at = self.timer_states.len();
                self.timer_places.insert(key.to_string(), at);
                self.timer_states.push((key.to_string(), state));
            }
        }
    }
    pub fn remove_timer_state(&mut self, key: &str) -> Option<TimerState> {
        let i = self.timer_places.remove(key)?;
        let state = self.timer_states.remove(i).1;
        // (Kept in the order they came: those after it move up.)
        for (at, (k, _)) in self.timer_states.iter().enumerate().skip(i) {
            *self.timer_places.get_mut(k).expect("a timer's place") = at;
        }
        Some(state)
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
        self.timer_states.clear();
        self.timer_places.clear();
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

    /// `update_logic_timers(delta)`.
    pub fn update_logic_timers(
        &mut self,
        host: &mut dyn IoHost,
        timer_things: &[EntityRef],
        delta: f64,
    ) {
        for &t in timer_things {
            let Some(props) = host.props(t) else { continue };
            if timer_runs(props) {
                let key = timer_key(props);
                self.tick_logic_timer(host, t, &key, delta);
            }
        }
    }

    /// One running timer's part of [`Self::update_logic_timers`], for who
    /// knows which run ([`timer_runs`]) and by what [`timer_key`]. Whether it
    /// fired: what the outputs set off may have started or stopped others.
    pub fn tick_logic_timer(
        &mut self,
        host: &mut dyn IoHost,
        t: EntityRef,
        key: &str,
        delta: f64,
    ) -> bool {
        if self.timing.timer_state(key).is_none() {
            let Some(props) = host.props(t) else {
                return false;
            };
            let interval = timer_interval(props);
            let state = self.timing.new_timer_state(interval);
            self.timing.set_timer_state(key, state);
        }
        let st = self.timing.timer_state_mut(key).unwrap();
        st.remaining -= delta;
        st.elapsed += delta;
        if st.remaining > 0.0 {
            return false;
        }
        st.last_fire = st.elapsed;
        let serial = st.serial;
        let interval = st.interval;

        self.fire_output(host, t, "OnTimer", None, None);

        let one_shot = host
            .props(t)
            .map(|p| truthy(p, "one_shot"))
            .unwrap_or(false);
        if one_shot {
            if let Some(p) = host.props_mut(t) {
                p.insert("timer_enabled", Value::Bool(false));
            }
            self.timing.remove_timer_state(key);
            self.fire_output(host, t, "OnFinished", None, None);
        } else if let Some(st) = self.timing.timer_state_mut(key) {
            // The Python resets the dict it was holding; if a handler
            // re-armed the timer meanwhile, that is a detached object.
            if st.serial == serial {
                st.remaining = interval;
            }
        }
        true
    }

    /// `update_light_fades(delta)`.
    pub fn update_light_fades(&mut self, host: &mut dyn IoHost, delta: f64) {
        if self.timing.light_fades.is_empty() {
            return;
        }
        let snapshot: Vec<(EntityRef, u64)> = self
            .timing
            .light_fades
            .iter()
            .map(|(k, f)| (*k, f.serial))
            .collect();
        let mut finished: Vec<(EntityRef, LightFade)> = Vec::new();
        for (key, serial) in snapshot {
            let Some(fade) = self
                .timing
                .light_fades
                .iter_mut()
                .find(|(k, f)| *k == key && f.serial == serial)
            else {
                continue;
            };
            let fade = &mut fade.1;
            fade.elapsed += delta;
            let t = if fade.duration <= 0.0 {
                1.0
            } else {
                (fade.elapsed / fade.duration).min(1.0)
            };
            let (from, to, end_off, entity) = (fade.from, fade.to, fade.end_off, fade.entity);
            let snapshot_state = fade.clone();
            if let Some(p) = host.props_mut(entity) {
                p.insert("intensity", Value::Float(from + (to - from) * t));
            }
            host.touch(entity);
            if t >= 1.0 {
                if let Some(p) = host.props_mut(entity) {
                    p.insert("intensity", Value::Float(to));
                    if end_off {
                        p.insert("state", Value::Str("off".into()));
                    }
                }
                finished.push((key, snapshot_state));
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
