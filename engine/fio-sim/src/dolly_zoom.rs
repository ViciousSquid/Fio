//! Dolly zoom: a trigger brush's view effect (purely visual).
//!
//! Python reference: `engine/dolly_zoom.py` (`settings`, `direction`,
//! `look_weight`, `fov_for`, `cast`, `DollyZoomRuntime`: `begin`, `end`,
//! `update`, `fov`) and its callers in `engine/logic_triggers.py`
//! (`_begin_dolly`, the update after the polls, the reset with the trigger
//! state) and `engine/logic_render.py` (the published view angle).
//!
//! A trigger with `dolly_zoom` on widens the player's view as they walk
//! through it, by how far they have come towards the wall straight ahead
//! along it (the focus, found when they step in); once they leave, the view
//! eases back. Only the angle the view is drawn with changes: the player,
//! their aim and the world do not know of it. A saved game holds none of it,
//! as Python's.

use fio_geometry::placement::world_box;
use fio_geometry::py::{py_float, py_str};
use fio_geometry::GeoCache;
use fio_json::{Map, Value};
use fio_logic::triggers::TriggerKey;
use fio_math::det;
use fio_physics::classify::is_solid_world_brush;
use fio_physics::grid::aabb_of;
use fio_world::{Handle, World};

/// The player's own vertical view angle, degrees (`Camera.fov`).
pub const PLAYER_FOV: f64 = 90.0;

const DEFAULT_RETURN_TIME: f64 = 0.6;
/// `LOOK_FULL`, `LOOK_NONE` (degrees), `LOOK_TIME`, `FOLLOW_TIME` (seconds).
const LOOK_FULL: f64 = 25.0;
const LOOK_NONE: f64 = 70.0;
const LOOK_TIME: f64 = 0.3;
const FOLLOW_TIME: f64 = 0.12;
const MAX_FOCUS_DISTANCE: f64 = 65536.0;
const MIN_DISTANCE: f64 = 16.0;

type P3 = [f64; 3];

/// `_number(value, default, bounds)`.
fn number(rec: &Map, key: &str, default: f64, lo: f64, hi: f64) -> f64 {
    match rec.get(key).and_then(py_float) {
        Some(v) if v.is_finite() => v.clamp(lo, hi),
        _ => default,
    }
}

/// `direction(brush)`: the set walk direction as (axis, sign); `None` for
/// `auto`.
pub fn direction(rec: &Map) -> Option<(usize, f64)> {
    let word = rec
        .get("dolly_direction")
        .filter(|v| v.truthy())
        .map(py_str)?;
    match word.trim().to_lowercase().as_str() {
        "east" => Some((0, 1.0)),
        "west" => Some((0, -1.0)),
        "north" => Some((2, 1.0)),
        "south" => Some((2, -1.0)),
        _ => None,
    }
}

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `look_weight(forward, axis, sign)`: 1 looking within [`LOOK_FULL`] of
/// the walk, 0 from [`LOOK_NONE`], smooth between.
pub fn look_weight(f: P3, axis: usize, sign: f64) -> f64 {
    let length = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
    if length <= 1e-9 {
        return 1.0;
    }
    let along = f[axis] * sign / length;
    let full = det::cos(LOOK_FULL.to_radians());
    let none = det::cos(LOOK_NONE.to_radians());
    smoothstep((along - none) / (full - none))
}

/// `fov_for(d0, d, fov0, strength, max_fov)`: the angle that keeps a focus
/// the size `(d0 / d) ** strength` asks for.
pub fn fov_for(d0: f64, d: f64, fov0: f64, strength: f64, max_fov: f64) -> f64 {
    let d0 = d0.max(MIN_DISTANCE);
    let d = d.max(MIN_DISTANCE);
    if d >= d0 {
        return fov0;
    }
    let half = det::tan(fov0.to_radians() * 0.5) * det::powf(d0 / d, strength);
    let fov = (2.0 * det::atan(half)).to_degrees();
    fov.max(fov0).min(max_fov.max(fov0))
}

/// `cast(origin, direction, brushes)` along one axis: how far the first
/// solid still brush (its box) is, or [`MAX_FOCUS_DISTANCE`]. A box the ray
/// starts inside is not a wall in front of it.
fn cast(world: &World, solver: &GeoCache, o: P3, axis: usize, sign: f64) -> f64 {
    let mut best = MAX_FOCUS_DISTANCE;
    for (r, rec) in world.brushes.records.iter().enumerate() {
        let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
        if world.brushes.hidden(r)
            || on("is_trigger")
            || on("is_door")
            || on("is_mover")
            || !is_solid_world_brush(rec)
        {
            continue;
        }
        let b = aabb_of(&world_box(rec, solver, None));
        let across = [0, 1, 2]
            .into_iter()
            .filter(|&k| k != axis)
            .all(|k| o[k] >= b[k] && o[k] <= b[k + 3]);
        let near = if sign > 0.0 { b[axis] } else { b[axis + 3] };
        let enter = (near - o[axis]) * sign;
        let inside = o[axis] >= b[axis] && o[axis] <= b[axis + 3];
        if across && !inside && 0.0 <= enter && enter < best {
            best = enter;
        }
    }
    best
}

/// `_Pass`: one walk through one dolly trigger.
#[derive(Clone, Debug)]
struct Pass {
    key: TriggerKey,
    axis: usize,
    sign: f64,
    focus: f64,
    d0: f64,
    entry: f64,
    strength: f64,
    max_fov: f64,
    ease_in: f64,
    return_time: f64,
    /// How much of it the player's eyes see now.
    look: f64,
}

impl Pass {
    fn target(&self, position: P3, fov0: f64) -> f64 {
        let along = position[self.axis];
        let d = (self.focus - along) * self.sign;
        let come = (along - self.entry) * self.sign;
        let ease = if self.ease_in <= 0.0 {
            1.0
        } else {
            smoothstep(come / self.ease_in)
        };
        fov_for(self.d0, d, fov0, self.strength * ease, self.max_fov)
    }
}

/// `DollyZoomRuntime`: the dolly triggers the player is walking through and
/// the view angle they make.
#[derive(Clone, Debug)]
pub struct DollyZoom {
    passes: Vec<Pass>,
    /// Degrees the view is widened by now, and a tick ago.
    extra: f64,
    before: f64,
    return_time: f64,
}

impl Default for DollyZoom {
    fn default() -> Self {
        DollyZoom {
            passes: Vec::new(),
            extra: 0.0,
            before: 0.0,
            return_time: DEFAULT_RETURN_TIME,
        }
    }
}

/// The view's forward for a yaw and pitch.
pub fn forward(angle: f64, pitch: f64) -> P3 {
    [
        det::sin(angle) * det::cos(pitch),
        det::sin(pitch),
        det::cos(angle) * det::cos(pitch),
    ]
}

impl DollyZoom {
    pub fn reset(&mut self) {
        self.passes.clear();
        self.extra = 0.0;
        self.before = 0.0;
    }

    /// Whether nothing is left to work out (`not active`, and the last step
    /// back has been shown).
    pub fn at_rest(&self) -> bool {
        self.passes.is_empty() && self.extra <= 1e-3 && self.before == self.extra
    }

    /// `begin(trigger, brush, eye, angle, brushes, pitch)`: the player
    /// stepped into dolly trigger `brush`.
    pub fn begin(
        &mut self,
        world: &World,
        solver: &GeoCache,
        key: &TriggerKey,
        brush: Handle,
        eye: P3,
        (angle, pitch): (f64, f64),
    ) {
        let Some(rec) = world.brushes.record(brush) else {
            return;
        };
        let b = aabb_of(&world_box(rec, solver, None));
        let (axis, sign) = direction(rec).unwrap_or_else(|| {
            let axis = if b[3] - b[0] >= b[5] - b[2] { 0 } else { 2 };
            let facing = if axis == 0 {
                det::sin(angle)
            } else {
                det::cos(angle)
            };
            let on = if facing.abs() > 0.2 {
                facing > 0.0
            } else {
                // Facing across it: towards its far end.
                eye[axis] <= 0.5 * (b[axis] + b[axis + 3])
            };
            (axis, if on { 1.0 } else { -1.0 })
        });
        let mut reach = cast(world, solver, eye, axis, sign);
        if reach >= MAX_FOCUS_DISTANCE {
            // Nothing ahead: the trigger's far face is the focus.
            let far = if sign > 0.0 { b[axis + 3] } else { b[axis] };
            reach = (far - eye[axis]).abs().max(MIN_DISTANCE);
        }
        let pass = Pass {
            key: key.clone(),
            axis,
            sign,
            focus: eye[axis] + sign * reach,
            d0: reach,
            entry: eye[axis],
            strength: number(rec, "dolly_strength", 2.0, 0.1, 5.0),
            max_fov: number(rec, "dolly_max_fov", 130.0, 60.0, 170.0),
            ease_in: number(rec, "dolly_ease_in", 64.0, 0.0, 4096.0),
            return_time: number(rec, "dolly_return_time", DEFAULT_RETURN_TIME, 0.0, 10.0),
            look: look_weight(forward(angle, pitch), axis, sign),
        };
        match self.passes.iter_mut().find(|p| p.key == *key) {
            Some(p) => *p = pass,
            None => self.passes.push(pass),
        }
    }

    /// `end(trigger)`: the player stepped out.
    pub fn end(&mut self, key: &TriggerKey) {
        if let Some(i) = self.passes.iter().position(|p| p.key == *key) {
            self.return_time = self.passes.remove(i).return_time;
        }
    }

    /// `update(delta, position, fov0, forward)`.
    pub fn update(&mut self, delta: f64, position: P3, fov0: f64, forward: P3) {
        let delta = delta.max(0.0);
        self.before = self.extra;
        if !self.passes.is_empty() {
            let follow = 1.0 - det::exp(-delta / LOOK_TIME);
            let mut target = 0.0f64;
            for p in &mut self.passes {
                let seen = look_weight(forward, p.axis, p.sign);
                p.look += (seen - p.look) * follow;
                if (seen - p.look).abs() < 0.01 {
                    p.look = seen;
                }
                target = target.max((p.target(position, fov0) - fov0) * p.look);
            }
            let alpha = 1.0 - det::exp(-delta / FOLLOW_TIME);
            self.extra += (target - self.extra) * alpha;
            if (target - self.extra).abs() < 0.05 {
                self.extra = target;
            }
        } else if self.extra > 0.0 {
            if self.return_time <= 0.0 {
                self.extra = 0.0;
            } else {
                let alpha = 1.0 - det::exp(-delta * 4.0 / self.return_time);
                self.extra -= self.extra * alpha;
                if self.extra < 0.05 {
                    self.extra = 0.0;
                }
            }
        }
    }

    /// Degrees the view is widened by at the latest tick (`extra`; `fov`
    /// draws the player's own angle below a thousandth).
    pub fn extra(&self) -> f64 {
        self.extra
    }

    /// The angle to draw with `t` of the way from the last tick to this one,
    /// so the lens moves as smoothly as the eye does.
    pub fn view_fov(&self, fov0: f64, t: f64) -> f64 {
        fov0 + self.before + (self.extra - self.before) * t
    }
}
