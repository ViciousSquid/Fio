//! What an explosion leaves for the presentation layers: the screen shake,
//! the sounds it queues, and the scorch marks on the floor.
//!
//! Python references: `engine/shake.py::ShakeRuntime` (`start`, `stop`,
//! `amplitude`, `apply`'s wobble), `game_state.queue_sound` (the dicts
//! `queue_explosion_sound` and `ExplosionRuntime._ignite` / `_put_out`
//! queue), and the scorch `DecalTable.add` of `ExplosionRuntime._scorch`.
//!
//! None of these touch the simulation. The renderer applies the shake to
//! the view ([`ShakeRuntime::wobble`]), draws the scorch decals, and the
//! audio layer drains the sounds.

use fio_json::Value;

/// `SHAKE_DEFAULTS['duration']`, `SHAKE_DURATION_RANGE`.
pub const SHAKE_DEFAULT_DURATION: f64 = 1.0;
pub const SHAKE_DURATION_RANGE: (f64, f64) = (0.05, 10.0);
/// `SHAKE_MAX_DEGREES`, `SHAKE_MAX_OFFSET`.
pub const SHAKE_MAX_DEGREES: f64 = 2.5;
pub const SHAKE_MAX_OFFSET: f64 = 4.0;
/// `_WOBBLE`: (frequency Hz, phase) pairs per axis: yaw, pitch, roll,
/// across, up.
pub const WOBBLE: [[(f64, f64); 2]; 5] = [
    [(13.0, 0.0), (21.7, 1.3)],
    [(15.3, 2.1), (24.1, 0.4)],
    [(9.1, 4.0), (17.9, 2.7)],
    [(11.7, 0.9), (19.3, 3.6)],
    [(14.1, 5.2), (22.9, 1.8)],
];

/// `shake._number(value, default, lo, hi)` on a number.
fn clamped(value: f64, default: f64, lo: f64, hi: f64) -> f64 {
    if value.is_nan() {
        return default;
    }
    lo.max(hi.min(value))
}

/// `ShakeRuntime`: the shakes running now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShakeRuntime {
    /// `shakes`: `(start, duration, intensity)`.
    pub shakes: Vec<(f64, f64, f64)>,
}

/// How the view is shaken at one moment ([`ShakeRuntime::wobble`]): turns
/// in degrees and offsets in world units, in camera space, applied as
/// `apply` does: translate (across, up), then roll about Z, pitch about X,
/// yaw about Y, all before the view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wobble {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub across: f64,
    pub up: f64,
}

impl ShakeRuntime {
    /// `start(intensity, duration, now)`: adds to any already running.
    pub fn start(&mut self, intensity: f64, duration: f64, now: f64) {
        let intensity = clamped(intensity, 0.0, 0.0, 1.0);
        if intensity <= 0.0 {
            return;
        }
        let duration = clamped(
            duration,
            SHAKE_DEFAULT_DURATION,
            SHAKE_DURATION_RANGE.0,
            SHAKE_DURATION_RANGE.1,
        );
        self.shakes.push((now, duration, intensity));
    }

    pub fn stop(&mut self) {
        self.shakes.clear();
    }

    /// `amplitude(now)`: 0..1, each shake fading out eased over its
    /// duration; the finished ones are dropped.
    pub fn amplitude(&mut self, now: f64) -> f64 {
        if self.shakes.is_empty() {
            return 0.0;
        }
        let mut total = 0.0;
        self.shakes.retain(|&(start, duration, intensity)| {
            let t = (now - start) / duration;
            if t >= 1.0 {
                return false;
            }
            if t > 0.0 {
                let fade = 1.0 - t;
                total += intensity * fade * fade;
            } else {
                total += intensity;
            }
            true
        });
        f64::min(total, 1.0)
    }

    /// `apply(view, now)`'s shake, as numbers (`None`: the view as it is).
    pub fn wobble(&mut self, now: f64) -> Option<Wobble> {
        if self.shakes.is_empty() {
            return None;
        }
        let a = self.amplitude(now);
        if a <= 0.0 {
            return None;
        }
        let w: Vec<f64> = WOBBLE
            .iter()
            .map(|[(f1, p1), (f2, p2)]| {
                0.6 * (6.283185307 * f1 * now + p1).sin() + 0.4 * (6.283185307 * f2 * now + p2).sin()
            })
            .collect();
        let degrees = a * SHAKE_MAX_DEGREES;
        let offset = a * SHAKE_MAX_OFFSET;
        Some(Wobble {
            yaw: w[0] * degrees,
            pitch: w[1] * degrees,
            roll: w[2] * degrees * 0.6,
            across: w[3] * offset,
            up: w[4] * offset,
        })
    }
}

/// One `game_state.queue_sound(...)` call.
#[derive(Clone, Debug, PartialEq)]
pub enum Sound {
    /// `{'action': 'play', 'file', 'volume', 'position', ['looping',
    /// 'entity_id', 'radius']}`.
    Play {
        file: &'static str,
        volume: f64,
        position: [f64; 3],
        looping: bool,
        /// `('barrel_fire', id(prop))`: the burning barrel the loop is of.
        entity: Option<fio_world::Handle>,
        /// `radius` (`None`: the audio layer's default).
        radius: Option<f64>,
    },
    /// `{'action': 'stop', 'entity_id': ('barrel_fire', id(prop))}`.
    Stop { entity: fio_world::Handle },
}

impl Sound {
    /// The dict Python queues, for comparisons with the oracle.
    pub fn to_value(&self) -> Value {
        let mut m = fio_json::Map::new();
        match self {
            Sound::Play {
                file,
                volume,
                position,
                looping,
                entity,
                radius,
            } => {
                m.insert("action", Value::Str("play".into()));
                m.insert("file", Value::Str((*file).into()));
                m.insert("volume", Value::Float(*volume));
                m.insert(
                    "position",
                    Value::Array(position.iter().map(|v| Value::Float(*v)).collect()),
                );
                if *looping {
                    m.insert("looping", Value::Bool(true));
                }
                if entity.is_some() {
                    m.insert("entity", Value::Bool(true));
                }
                if let Some(r) = radius {
                    m.insert("radius", Value::Float(*r));
                }
            }
            Sound::Stop { .. } => {
                m.insert("action", Value::Str("stop".into()));
                m.insert("entity", Value::Bool(true));
            }
        }
        Value::Object(m)
    }
}

/// A scorch mark (`DecalTable.add(centre, forward, width, depth, layer,
/// now, roll, kind=IMAGE)`): the renderer draws `image` from
/// `assets/textures/decals` in a box `width` across and `depth` deep along
/// `forward`, turned `roll` radians about it, fading as blood does.
#[derive(Clone, Debug, PartialEq)]
pub struct Scorch {
    pub centre: [f64; 3],
    pub forward: [f64; 3],
    pub width: f64,
    pub depth: f64,
    pub image: &'static str,
    pub born: f64,
    pub roll: f64,
}
