//! A model Prop's Rotate animation in Play: one motion per rotating model,
//! stepped at the head of every tick.
//!
//! Python reference: `engine/model_rotate.py` (`RotateMotion`, `approach`,
//! `axis_index`, `rotate_mode` / `rotate_speed` / `rotate_angle` /
//! `rotate_ease`, `rotates_in_play`) and `engine/prop_runtime.py::
//! PropSession` (`_start_rotations`, `update_rotations`), called from
//! `engine/logic_thread.py::_tick_play_mode` after the movers and before
//! the player moves.
//!
//! The angle is runtime state (`Prop._rotate_angle`), never a property: it
//! lives here, per thing handle, and the entity table reads it for
//! `model_base_matrix` ([`crate::entity_table`]).
//!
//! The Prop inputs `StartRotate`, `StopRotate`, `ToggleRotate`,
//! `ReverseRotate` and `SetRotateSpeed` ([`input`]) act on it in their chain
//! and fire `OnRotateStarted` / `OnRotateStopped`; a motion that comes to
//! rest by itself fires `OnRotateStopped` from [`update`]. Beats per turn
//! (`rotate_beats`, Rust's own) fires `OnRotateBeat` as the angle passes each
//! of that many even marks round the turn. A solid model's
//! collision turns with it (`crate::groups::CarriedModels`), and a saved
//! game carries every motion's progress.
//!
//! A motion that a step leaves as it was (one at rest) is stepped no more until
//! an input, a saved game or a write to its Prop says otherwise
//! ([`Rotations::moving`]).

use fio_math::det;

use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_logic::manager::IoManager;
use fio_world::fasthash::FastMap;
use fio_world::{Handle, World};

use crate::assets::Assets;
use crate::entity_rows::ModelTurn;
use crate::io_host::Host;

const MAX_ROTATE_SPEED: f64 = 36000.0;
const MAX_ROTATE_ANGLE: f64 = 3600.0;
const MAX_ROTATE_EASE: f64 = 60.0;
const MAX_ROTATE_BEATS: f64 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Continuous,
    Swing,
    Turn,
}

/// `_finite(value, default)`.
fn finite(v: Option<&Value>, default: f64) -> f64 {
    match v {
        None => default,
        Some(v) => match py_float(v) {
            Some(f) if f.is_finite() => f,
            _ => default,
        },
    }
}

/// `_clamp(value, lo, hi)`: `max(lo, min(hi, value))`.
fn clamp(value: f64, lo: f64, hi: f64) -> f64 {
    let m = if value < hi { value } else { hi };
    if m > lo {
        m
    } else {
        lo
    }
}

/// Python's `max(0.0, x)`.
fn at_least_zero(x: f64) -> f64 {
    if x > 0.0 {
        x
    } else {
        0.0
    }
}

/// Python's float `a % b` for positive `b`.
fn py_mod(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r != 0.0 && (r < 0.0) != (b < 0.0) {
        r + b
    } else if r == 0.0 {
        0.0f64.copysign(b)
    } else {
        r
    }
}

fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(Value::truthy)
}

/// `rotates_in_play(props)`: on, a model, and no physics.
pub fn rotates_in_play(props: &Map) -> bool {
    truthy(props.get("rotate_enabled"))
        && truthy(props.get("model_path"))
        && !truthy(props.get("physics_enabled"))
}

/// `rotate_mode(props)`.
pub fn rotate_mode(props: &Map) -> Mode {
    let text = match props.get("rotate_mode").filter(|v| v.truthy()) {
        Some(v) => py_str(v).trim().to_lowercase(),
        None => return Mode::Continuous,
    };
    match text.as_str() {
        "swing" => Mode::Swing,
        "turn" => Mode::Turn,
        _ => Mode::Continuous,
    }
}

/// `rotate_speed(props)`: degrees a second, clamped, signed.
pub fn rotate_speed(v: Option<&Value>) -> f64 {
    clamp(finite(v, 90.0), -MAX_ROTATE_SPEED, MAX_ROTATE_SPEED)
}

/// `rotate_angle(props)`.
fn rotate_angle(props: &Map) -> f64 {
    clamp(
        finite(props.get("rotate_angle"), 90.0),
        -MAX_ROTATE_ANGLE,
        MAX_ROTATE_ANGLE,
    )
}

/// `rotate_ease(props)`.
fn rotate_ease(props: &Map) -> f64 {
    clamp(finite(props.get("rotate_ease"), 0.6), 0.0, MAX_ROTATE_EASE)
}

/// Beats per turn: whole, none unless asked for.
fn rotate_beats(props: &Map) -> f64 {
    clamp(
        finite(props.get("rotate_beats"), 0.0),
        0.0,
        MAX_ROTATE_BEATS,
    )
    .round()
}

/// `axis_index(axis, bounds)`: the model axis named, `auto` (or anything
/// else) the thinnest extent of `bounds` — ties to Z, then Y — and Z when
/// the bounds are unknown.
pub fn axis_index(axis: Option<&Value>, bounds: Option<([f64; 3], [f64; 3])>) -> u8 {
    let key = match axis.filter(|v| v.truthy()) {
        Some(v) => py_str(v).trim().to_lowercase(),
        None => "auto".into(),
    };
    match key.as_str() {
        "x" => return 0,
        "y" => return 1,
        "z" => return 2,
        _ => {}
    }
    if let Some((lo, hi)) = bounds {
        let extent = [
            (hi[0] - lo[0]).abs(),
            (hi[1] - lo[1]).abs(),
            (hi[2] - lo[2]).abs(),
        ];
        if extent.iter().all(|e| e.is_finite()) {
            let smallest = extent.iter().copied().fold(f64::INFINITY, f64::min);
            for index in [2u8, 1, 0] {
                if extent[usize::from(index)] == smallest {
                    return index;
                }
            }
        }
    }
    2
}

/// `approach(current, target, rate, delta)`.
fn approach(current: f64, target: f64, rate: Option<f64>, delta: f64) -> f64 {
    let Some(rate) = rate else { return target };
    let step = at_least_zero(rate) * at_least_zero(delta);
    if (target - current).abs() <= step {
        target
    } else if target > current {
        current + step
    } else {
        current - step
    }
}

fn smoothstep(t: f64) -> f64 {
    let t = clamp(t, 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The authored settings a motion reads each step, parsed once per
/// property revision instead of every tick.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    mode: Mode,
    ease: f64,
    angle: f64,
    beats: f64,
}

impl Settings {
    fn of(props: &Map) -> Self {
        Settings {
            mode: rotate_mode(props),
            ease: rotate_ease(props),
            angle: rotate_angle(props),
            beats: rotate_beats(props),
        }
    }
}

/// `RotateMotion`: one model's Rotate animation, stepped in time.
#[derive(Clone, Debug, PartialEq)]
pub struct RotateMotion {
    settings: Settings,
    pub speed: f64,
    pub direction: f64,
    eased_to: Option<f64>,
    span: f64,
    pub running: bool,
    /// The model's rotation now, degrees.
    pub angle: f64,
    pub velocity: f64,
    pub amount: f64,
    pub phase: f64,
    pub turned: f64,
}

impl RotateMotion {
    /// `RotateMotion(props)`: running when `rotate_autostart` says so.
    pub fn new(props: &Map) -> Self {
        let running = truthy(props.get("rotate_autostart"));
        let speed = rotate_speed(props.get("rotate_speed"));
        let mut motion = RotateMotion {
            settings: Settings::of(props),
            speed,
            direction: 1.0,
            eased_to: None,
            span: 1.0,
            running,
            angle: 0.0,
            velocity: if running { speed } else { 0.0 },
            amount: if running { 1.0 } else { 0.0 },
            phase: 0.0,
            turned: if running { 1.0 } else { 0.0 },
        };
        motion.sync();
        motion
    }

    /// `snapshot()`: what a save game carries of a motion (`SAVED`).
    pub fn snapshot(&self) -> Map {
        let mut out = Map::new();
        out.insert("running", Value::Bool(self.running));
        for (key, v) in [
            ("direction", self.direction),
            ("speed", self.speed),
            ("angle", self.angle),
            ("velocity", self.velocity),
            ("amount", self.amount),
            ("phase", self.phase),
            ("turned", self.turned),
        ] {
            out.insert(key, Value::Float(v));
        }
        out
    }

    /// `restore(saved)`: take up the progress [`Self::snapshot`] recorded;
    /// an entry that is not one is left alone. Whether it was taken.
    pub fn restore(&mut self, saved: &Map) -> bool {
        let number = |key: &str| {
            saved
                .get(key)
                .and_then(fio_geometry::py::py_float)
                .filter(|v| v.is_finite())
        };
        let Some(running) = saved.get("running").map(Value::truthy) else {
            return false;
        };
        let (Some(direction), Some(speed), Some(angle), Some(velocity)) = (
            number("direction"),
            number("speed"),
            number("angle"),
            number("velocity"),
        ) else {
            return false;
        };
        let (Some(amount), Some(phase), Some(turned)) =
            (number("amount"), number("phase"), number("turned"))
        else {
            return false;
        };
        self.running = running;
        self.direction = if direction < 0.0 { -1.0 } else { 1.0 };
        self.speed = rotate_speed(Some(&Value::Float(speed)));
        self.angle = if self.settings.mode == Mode::Continuous {
            py_mod(angle, 360.0)
        } else {
            angle
        };
        self.velocity = velocity;
        self.amount = clamp(amount, 0.0, 1.0);
        self.phase = py_mod(phase, 2.0 * std::f64::consts::PI);
        self.turned = clamp(turned, 0.0, 1.0);
        self.eased_to = None;
        self.sync();
        true
    }

    /// All of it that a step reads or changes, bit for bit.
    fn stands(&self) -> [u64; 10] {
        let of = [
            self.speed,
            self.direction,
            self.angle,
            self.velocity,
            self.amount,
            self.phase,
            self.turned,
            self.span,
        ];
        let mut out = [0; 10];
        for (o, v) in out.iter_mut().zip(of) {
            *o = v.to_bits();
        }
        out[8] = u64::from(self.running) | u64::from(self.eased_to.is_some()) << 1;
        out[9] = self.eased_to.map_or(0, f64::to_bits);
        out
    }

    pub fn start(&mut self) -> bool {
        !std::mem::replace(&mut self.running, true)
    }

    pub fn stop(&mut self) -> bool {
        std::mem::replace(&mut self.running, false)
    }

    /// `moving`: whether it is still turning (a stopped one may still be
    /// coasting).
    pub fn moving(&self) -> bool {
        match self.settings.mode {
            Mode::Continuous => self.velocity != 0.0,
            Mode::Swing => self.amount != 0.0,
            Mode::Turn => self.turned != if self.running { 1.0 } else { 0.0 },
        }
    }

    /// Whether the step of `delta` seconds just taken from the angle `was`
    /// passed one of the marks its beats stand at: every `360 / beats`
    /// degrees from the angle it was placed at. One beat a step at most.
    pub fn beat(&self, was: f64, delta: f64) -> bool {
        let Settings { mode, beats, .. } = self.settings;
        if beats <= 0.0 {
            return false;
        }
        // (A Continuous angle wraps at a full turn.)
        let now = match mode {
            Mode::Continuous => was + self.velocity * delta,
            _ => self.angle,
        };
        let mark = |angle: f64| (angle * beats / 360.0).floor();
        mark(was) != mark(now)
    }

    /// `step(delta)`; returns whether it came to rest (`'stopped'`).
    pub fn step(&mut self, delta: f64) -> bool {
        let delta = at_least_zero(delta);
        let Settings {
            mode, ease, angle, ..
        } = self.settings;
        let mut stopped = false;
        match mode {
            Mode::Continuous => {
                let target = if self.running {
                    self.speed * self.direction
                } else {
                    0.0
                };
                if self.velocity != target {
                    let was = self.velocity;
                    if Some(target) != self.eased_to {
                        self.eased_to = Some(target);
                        // max(abs(speed), abs(velocity), 1.0)
                        let mut span = self.speed.abs();
                        if self.velocity.abs() > span {
                            span = self.velocity.abs();
                        }
                        if 1.0 > span {
                            span = 1.0;
                        }
                        self.span = span;
                    }
                    let rate = if ease <= 0.0 {
                        None
                    } else {
                        Some(self.span / ease)
                    };
                    self.velocity = approach(self.velocity, target, rate, delta);
                    if was != 0.0 && self.velocity == 0.0 && !self.running {
                        stopped = true;
                    }
                }
                if self.velocity != 0.0 {
                    self.angle = py_mod(self.angle + self.velocity * delta, 360.0);
                }
            }
            Mode::Swing => {
                let target = if self.running { 1.0 } else { 0.0 };
                if self.amount != target {
                    let was = self.amount;
                    let rate = if ease <= 0.0 { None } else { Some(1.0 / ease) };
                    self.amount = approach(self.amount, target, rate, delta);
                    if was != 0.0 && self.amount == 0.0 && !self.running {
                        stopped = true;
                    }
                }
                let arc = angle.abs();
                if self.amount != 0.0 && arc > 1e-6 {
                    let peak = self.speed.abs();
                    let half = arc / 2.0;
                    let omega = if half > 0.0 { peak / half } else { 0.0 };
                    self.phase += omega * self.direction * self.amount * delta;
                    self.phase = py_mod(self.phase, 2.0 * std::f64::consts::PI);
                }
                self.angle = (arc / 2.0) * det::sin(self.phase);
            }
            Mode::Turn => {
                let target = if self.running { 1.0 } else { 0.0 };
                if self.turned != target {
                    let span = angle.abs();
                    let peak = self.speed.abs();
                    let rate = if span <= 1e-6 {
                        if peak <= 0.0 {
                            Some(0.0)
                        } else {
                            None
                        }
                    } else if peak <= 0.0 {
                        Some(0.0)
                    } else {
                        Some(peak / span)
                    };
                    self.turned = approach(self.turned, target, rate, delta);
                    if self.turned == target {
                        stopped = true;
                    }
                }
            }
        }
        self.sync();
        stopped
    }

    fn sync(&mut self) {
        match self.settings.mode {
            Mode::Turn => self.angle = self.settings.angle * smoothstep(self.turned),
            Mode::Swing => self.angle = (self.settings.angle.abs() / 2.0) * det::sin(self.phase),
            Mode::Continuous => {}
        }
    }
}

/// One rotating model.
#[derive(Clone, Debug)]
pub struct Rotation {
    pub handle: Handle,
    /// `Prop._rotate_axis`: 0, 1 or 2.
    pub axis: u8,
    pub motion: RotateMotion,
    /// Its angle before the last step, for [`crate::motion`].
    pub(crate) was: f64,
    /// The thing revision the motion's settings were read at.
    revision: u32,
}

impl Rotation {
    /// `Prop._rotate_angle` / `_rotate_axis`, as the entity table reads them.
    pub fn turn(&self) -> ModelTurn {
        ModelTurn {
            angle: self.motion.angle,
            axis: self.axis,
        }
    }
}

/// `PropSession.rotations`: every Rotate of the session, in thing order.
#[derive(Clone, Debug, Default)]
pub struct Rotations {
    items: Vec<Rotation>,
    of: FastMap<Handle, u32>,
    /// The items the next step may change, ascending.
    moving: Vec<u32>,
    /// The Props whose angle may have changed since
    /// [`Rotations::take_turned`].
    turned: Vec<Handle>,
    /// Scratch.
    told: Vec<Handle>,
    /// `PropSession.pickup_clock`: seconds the Rotate clock has run this
    /// session (the weapon pickups' spin turns with it; it stands while
    /// the world is paused).
    pub pickup_clock: f64,
}

impl Rotations {
    /// `PropSession._start_rotations` over the world's Props.
    pub fn start(world: &World, assets: &mut Assets) -> Self {
        let things = &world.things;
        let mut items = Vec::new();
        for row in 0..things.len() {
            // Props only (`prop`, `prop_physics`); the cheap test first.
            let props = &things.props[row];
            if !matches!(&*things.kind[row], "prop" | "propphysics") || !rotates_in_play(props) {
                continue;
            }
            let named = match props.get("rotate_axis") {
                Some(v) => matches!(py_str(v).to_lowercase().as_str(), "x" | "y" | "z"),
                None => false,
            };
            let bounds = if named {
                None
            } else {
                props
                    .get("model_path")
                    .and_then(|path| crate::model_cache::bounds(assets, &py_str(path)))
            };
            items.push(Rotation {
                handle: things.handle(row),
                axis: axis_index(props.get("rotate_axis"), bounds),
                motion: RotateMotion::new(props),
                was: 0.0,
                revision: things.revision[row],
            });
        }
        let mut out = Rotations {
            of: items.iter().zip(0..).map(|(i, k)| (i.handle, k)).collect(),
            items,
            ..Rotations::default()
        };
        out.wake_all();
        out
    }

    fn wake_all(&mut self) {
        self.moving = (0..self.items.len() as u32).collect();
        self.turned = self.items.iter().map(|i| i.handle).collect();
    }

    /// The items a tick goes over.
    pub fn moving(&self) -> &[u32] {
        &self.moving
    }

    /// Something has written item `i`.
    fn wake(&mut self, i: u32) {
        if let Err(at) = self.moving.binary_search(&i) {
            self.moving.insert(at, i);
        }
    }

    pub fn of(&self, prop: Handle) -> Option<&Rotation> {
        self.of.get(&prop).map(|&i| &self.items[i as usize])
    }

    /// There is no collision to turn with the Props.
    pub fn nobody_follows(&mut self) {
        self.turned.clear();
    }

    /// The Props that have turned (or may have) since the last call.
    pub fn take_turned(&mut self, out: &mut Vec<Handle>) {
        out.clear();
        out.append(&mut self.turned);
    }

    pub fn items(&self) -> &[Rotation] {
        &self.items
    }

    /// The motions, for a saved game to be put back on.
    pub(crate) fn items_mut(&mut self) -> &mut [Rotation] {
        self.wake_all();
        &mut self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl Rotation {
    /// The motion reads its authored settings every step in Python; here
    /// only when the thing was written since.
    fn refresh(&mut self, world: &World) {
        if let Some(row) = world.things.row(self.handle) {
            if world.things.revision[row] != self.revision {
                self.revision = world.things.revision[row];
                self.motion.settings = Settings::of(&world.things.props[row]);
            }
        }
    }
}

fn fire(io: &mut IoManager, host: &mut Host<'_>, prop: Handle, output: &str) {
    let e = host.thing_ref(prop);
    io.fire_output(host, e, output, None, None);
}

/// `PropSession.update_rotations(delta)`: every Rotate a tick further;
/// `OnRotateBeat` of one that passes a beat, `OnRotateStopped` of one that
/// comes to rest.
pub fn update(io: &mut IoManager, host: &mut Host<'_>, delta: f64) {
    host.state.rotations.pickup_clock += delta;
    if host.state.rotations.items.is_empty() {
        return;
    }
    host.state.watch.sync(host.world);
    read_written(host);
    let mut from = 0;
    // (An output may set going those after this one.)
    while let Some(&i) = {
        let moving = &host.state.rotations.moving;
        moving.get(moving.partition_point(|&i| i < from))
    } {
        from = i + 1;
        fio_prof::tally::rows(1);
        let r = &mut host.state.rotations;
        let item = &mut r.items[i as usize];
        item.refresh(host.world);
        // (One at rest is stepped until a step changes nothing: its two are
        // the same from then on.)
        item.was = item.motion.angle;
        let before = item.motion.stands();
        let stopped = item.motion.step(delta);
        let beat = item.motion.beat(item.was, delta);
        let prop = item.handle;
        if item.motion.angle.to_bits() != before[2] {
            r.turned.push(prop);
        }
        if item.motion.stands() == before {
            // The next step would do as little.
            if let Ok(at) = r.moving.binary_search(&i) {
                r.moving.remove(at);
            }
        }
        if beat {
            fire(io, host, prop, "OnRotateBeat");
        }
        if stopped {
            fire(io, host, prop, "OnRotateStopped");
        }
        if beat || stopped {
            host.state.watch.sync(host.world);
            read_written(host);
        }
    }
}

/// The motions of the Props written since the last call are stepped again.
fn read_written(host: &mut Host<'_>) {
    let r = &mut host.state.rotations;
    if host.state.watch.take(crate::watch::TURNS, &mut r.told) {
        for h in std::mem::take(&mut r.told) {
            if let Some(&i) = r.of.get(&h) {
                r.wake(i);
            }
        }
    } else {
        r.moving = (0..r.items.len() as u32).collect();
    }
}

/// A Prop's rotate inputs (`start_rotate`, `stop_rotate`, `toggle_rotate`,
/// `reverse_rotate`, `set_rotate_speed`); nothing for a Prop without Rotate.
pub fn input(io: &mut IoManager, host: &mut Host<'_>, prop: Handle, input: &str, param: &str) {
    let rotations = &mut host.state.rotations;
    let Some(&i) = rotations.of.get(&prop) else {
        return;
    };
    rotations.wake(i);
    let item = &mut rotations.items[i as usize];
    item.refresh(host.world);
    let motion = &mut item.motion;
    let turn_back = input == "reverserotate" && motion.settings.mode == Mode::Turn;
    let start = match input {
        "startrotate" => true,
        "stoprotate" => false,
        "togglerotate" => !motion.running,
        "reverserotate" if turn_back => !motion.running,
        "reverserotate" => {
            motion.direction = -motion.direction;
            return;
        }
        _ => {
            if let Some(speed) = fio_logic::pystr::py_float_parse(param) {
                motion.speed = rotate_speed(Some(&Value::Float(speed)));
            }
            return;
        }
    };
    if start {
        if motion.start() {
            fire(io, host, prop, "OnRotateStarted");
        }
    } else if motion.stop() && !motion.moving() {
        // (One still coasting reports it when it has come to rest.)
        fire(io, host, prop, "OnRotateStopped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, Value)]) -> Map {
        let mut m = Map::new();
        for (k, v) in pairs {
            m.insert(*k, v.clone());
        }
        m
    }

    /// tests/engine/test_model_rotate.py: an autostarted Continuous motion
    /// is at speed at once and wraps at 360.
    #[test]
    fn continuous_autostart_turns_at_speed() {
        let p = props(&[
            ("rotate_autostart", Value::Bool(true)),
            ("rotate_speed", Value::Float(-70.0)),
        ]);
        let mut m = RotateMotion::new(&p);
        assert!(m.running);
        m.step(1.0 / 60.0);
        // Python: (0.0 + -70.0 / 60) % 360.0
        assert_eq!(m.angle, py_mod(-70.0 * (1.0 / 60.0), 360.0));
        assert!(m.angle > 358.0);
    }

    #[test]
    fn continuous_eases_up_from_rest_and_coasts_down() {
        let p = props(&[
            ("rotate_speed", Value::Float(90.0)),
            ("rotate_ease", Value::Float(1.0)),
        ]);
        let mut m = RotateMotion::new(&p);
        assert_eq!(m.velocity, 0.0);
        assert!(m.start());
        m.step(0.5);
        assert_eq!(m.velocity, 45.0);
        m.step(1.0);
        assert_eq!(m.velocity, 90.0);
        assert!(m.stop());
        assert!(!m.step(0.5));
        assert!(m.step(1.0), "reports 'stopped' when it comes to rest");
        assert_eq!(m.velocity, 0.0);
    }

    /// Six beats a turn: six and no more, either way round, evenly spaced;
    /// none unless asked for.
    #[test]
    fn beats_come_evenly_round_the_turn() {
        for speed in [60.0, -48.0, 61.7] {
            let beats = |n: f64| {
                let mut m = RotateMotion::new(&props(&[
                    ("rotate_autostart", Value::Bool(true)),
                    ("rotate_speed", Value::Float(speed)),
                    ("rotate_beats", Value::Float(n)),
                ]));
                let mut at = Vec::new();
                for tick in 0..60 * 60 {
                    let was = m.angle;
                    m.step(1.0 / 60.0);
                    if m.beat(was, 1.0 / 60.0) {
                        at.push(tick);
                    }
                }
                at
            };
            assert!(beats(0.0).is_empty());
            let at = beats(6.0);
            // A minute of it: a beat each 60 degrees.
            let whole = f64::abs(speed);
            assert!(
                (at.len() as f64 - whole).abs() <= 1.0,
                "{speed}: {}",
                at.len()
            );
            let every = 60.0 / whole * 60.0;
            for pair in at.windows(2) {
                let apart = f64::from(pair[1] - pair[0]);
                assert!((apart - every).abs() <= 1.0, "{speed}: {apart} ticks");
            }
        }
    }

    #[test]
    fn turn_goes_to_its_angle_and_back() {
        let p = props(&[
            ("rotate_mode", Value::Str("turn".into())),
            ("rotate_angle", Value::Float(90.0)),
            ("rotate_speed", Value::Float(90.0)),
        ]);
        let mut m = RotateMotion::new(&p);
        assert_eq!(m.angle, 0.0);
        m.start();
        m.step(0.5);
        assert_eq!(m.angle, 90.0 * smoothstep(0.5));
        assert!(m.step(1.0));
        assert_eq!(m.angle, 90.0);
    }

    #[test]
    fn auto_axis_is_the_thinnest_extent() {
        let auto = Value::Str("auto".into());
        assert_eq!(
            axis_index(Some(&auto), Some(([0.0; 3], [4.0, 1.0, 4.0]))),
            1
        );
        assert_eq!(
            axis_index(Some(&auto), Some(([0.0; 3], [2.0, 2.0, 2.0]))),
            2,
            "ties go to Z"
        );
        assert_eq!(axis_index(Some(&auto), None), 2);
        assert_eq!(axis_index(Some(&Value::Str(" X ".into())), None), 0);
    }

    #[test]
    fn python_modulo_takes_the_divisors_sign() {
        assert_eq!(py_mod(-10.0, 360.0), 350.0);
        assert_eq!(py_mod(370.0, 360.0), 10.0);
        assert_eq!(py_mod(360.0, 360.0), 0.0);
    }
}
