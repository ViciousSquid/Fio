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
//! Not ported: the I/O side (`StartRotate` / `StopRotate` / `ToggleRotate`
//! / `ReverseRotate` / `SetRotateSpeed` inputs and the `OnRotateStopped`
//! output — [`Rotations::update`] reports nothing), a solid model's
//! collision following its turn (`logic_groups.follow_models`), and save
//! games. The motions' control methods are here for the I/O port to call.

use fio_math::det;
use std::path::PathBuf;

use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_world::{Handle, World};

use crate::entity_rows::ModelTurn;
use crate::model_bounds;

const MAX_ROTATE_SPEED: f64 = 36000.0;
const MAX_ROTATE_ANGLE: f64 = 3600.0;
const MAX_ROTATE_EASE: f64 = 60.0;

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
}

impl Settings {
    fn of(props: &Map) -> Self {
        Settings {
            mode: rotate_mode(props),
            ease: rotate_ease(props),
            angle: rotate_angle(props),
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

    pub fn start(&mut self) -> bool {
        !std::mem::replace(&mut self.running, true)
    }

    pub fn stop(&mut self) -> bool {
        std::mem::replace(&mut self.running, false)
    }

    pub fn toggle(&mut self) -> bool {
        if self.running {
            self.stop()
        } else {
            self.start()
        }
    }

    pub fn reverse(&mut self) -> bool {
        if self.settings.mode == Mode::Turn {
            return self.toggle();
        }
        self.direction = -self.direction;
        true
    }

    pub fn set_speed(&mut self, speed: &Value) {
        self.speed = rotate_speed(Some(speed));
    }

    /// `step(delta)`; returns whether it came to rest (`'stopped'`).
    pub fn step(&mut self, delta: f64) -> bool {
        let delta = at_least_zero(delta);
        let Settings { mode, ease, angle } = self.settings;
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

    /// The editor's Preview of a model's Rotate (`RotatePreview.start`),
    /// from rest and set going, whether or not it rotates in Play. `None`
    /// for a thing with no model, or one physics turns.
    pub fn preview(world: &World, handle: Handle) -> Option<Self> {
        let row = world.things.row(handle)?;
        let props = &world.things.props[row];
        if !truthy(props.get("model_path")) || truthy(props.get("physics_enabled")) {
            return None;
        }
        let mut motion = RotateMotion::new(props);
        (motion.velocity, motion.amount, motion.turned) = (0.0, 0.0, 0.0);
        motion.running = true;
        motion.sync();
        Some(Rotation {
            handle,
            axis: axis_of(props, &mut None),
            motion,
            revision: world.things.revision[row],
        })
    }

    /// One step of a Preview: a setting changed since is followed (another
    /// mode or axis starts again). `Some(true)`: a Turn came to rest;
    /// `None`: over, the model gone or no longer turned by Rotate.
    pub fn preview_step(&mut self, world: &World, delta: f64) -> Option<bool> {
        let row = world.things.row(self.handle)?;
        if world.things.revision[row] != self.revision {
            let fresh = Self::preview(world, self.handle)?;
            if fresh.axis != self.axis || fresh.motion.settings.mode != self.motion.settings.mode {
                *self = fresh;
            } else {
                self.motion.settings = fresh.motion.settings;
                self.motion.speed = fresh.motion.speed;
                self.revision = fresh.revision;
            }
        }
        Some(self.motion.step(delta) && self.motion.settings.mode == Mode::Turn)
    }
}

/// The model axis `props` turn about: named, or the model's thinnest.
/// `root`: the project, found once.
fn axis_of(props: &Map, root: &mut Option<Option<PathBuf>>) -> u8 {
    let named = match props.get("rotate_axis") {
        Some(v) => matches!(py_str(v).to_lowercase().as_str(), "x" | "y" | "z"),
        None => false,
    };
    let bounds = if named {
        None
    } else {
        let root = root.get_or_insert_with(model_bounds::project_root);
        match (root, props.get("model_path")) {
            (Some(root), Some(path)) => model_bounds::model_bounds(root, &py_str(path)),
            _ => None,
        }
    };
    axis_index(props.get("rotate_axis"), bounds)
}

/// `PropSession.rotations`: every Rotate of the session, in thing order.
#[derive(Clone, Debug, Default)]
pub struct Rotations {
    items: Vec<Rotation>,
    /// `PropSession.pickup_clock`: seconds the Rotate clock has run this
    /// session (the weapon pickups' spin turns with it; it stands while
    /// the world is paused).
    pub pickup_clock: f64,
}

impl Rotations {
    /// `PropSession._start_rotations` over the world's Props.
    pub fn start(world: &World) -> Self {
        let things = &world.things;
        let mut items = Vec::new();
        let mut root: Option<Option<PathBuf>> = None;
        for row in 0..things.len() {
            // Props only (`prop`, `prop_physics`); the cheap test first.
            let props = &things.props[row];
            if !matches!(&*things.kind[row], "prop" | "propphysics") || !rotates_in_play(props) {
                continue;
            }
            items.push(Rotation {
                handle: things.handle(row),
                axis: axis_of(props, &mut root),
                motion: RotateMotion::new(props),
                revision: things.revision[row],
            });
        }
        Rotations {
            items,
            pickup_clock: 0.0,
        }
    }

    /// `PropSession.update_rotations(delta)`.
    pub fn update(&mut self, world: &World, delta: f64) {
        self.pickup_clock += delta;
        let things = &world.things;
        for item in &mut self.items {
            // The motion reads its authored settings every step in Python;
            // here only when the thing was written since.
            if let Some(row) = things.row(item.handle) {
                if things.revision[row] != item.revision {
                    item.revision = things.revision[row];
                    item.motion.settings = Settings::of(&things.props[row]);
                }
            }
            item.motion.step(delta);
        }
    }

    pub fn items(&self) -> &[Rotation] {
        &self.items
    }

    /// The motions, for a saved game to be put back on.
    pub(crate) fn items_mut(&mut self) -> &mut [Rotation] {
        &mut self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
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
