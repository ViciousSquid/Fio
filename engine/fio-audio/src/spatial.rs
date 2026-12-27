//! Where a sound is heard from: the positional mix of a source against the
//! listener (the camera), and the channel volumes pygame turns it into.
//!
//! Python reference: `engine/view_audio.py` (`_sound_radius_gain`,
//! `_spatial_sound_mix`, `_process_sound_queue.apply_mix`),
//! `engine/camera.py::get_front_vector`, and pygame's `Channel.set_volume`
//! (`Mix_Volume` / `Mix_SetPanning`). The numbers follow Python's types:
//! the source, listener and pan in float32 (NumPy float32, PyGLM `vec3`),
//! the gain and the pan angle in float64.

/// The listener: the camera's position and front vector (PyGLM float32).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub pos: [f32; 3],
    pub front: [f32; 3],
}

/// The one of `listeners` (at least one) nearest to `position`; the first
/// for a sound that is nowhere.
pub fn nearest(listeners: &[Listener], position: Option<[f64; 3]>) -> &Listener {
    let Some(at) = position.filter(|_| listeners.len() > 1) else { return &listeners[0] };
    let far = |l: &Listener| (0..3).map(|k| (at[k] - f64::from(l.pos[k])).powi(2)).sum::<f64>();
    let first = &listeners[0];
    listeners[1..].iter().fold(first, |best, l| if far(l) < far(best) { l } else { best })
}

impl Default for Listener {
    fn default() -> Self {
        Listener { pos: [0.0; 3], front: [0.0, 0.0, -1.0] }
    }
}

/// `Camera.get_front_vector()` for yaw and pitch in degrees: the
/// trigonometry in float64 (Python floats), the vector float32.
pub fn front_from_yaw_pitch(yaw_deg: f64, pitch_deg: f64) -> [f32; 3] {
    let (y, p) = (yaw_deg.to_radians(), pitch_deg.to_radians());
    normalize([(y.cos() * p.cos()) as f32, p.sin() as f32, (y.sin() * p.cos()) as f32])
}

/// `glm.normalize`: `v * inversesqrt(dot(v, v))`.
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let inv = 1.0 / (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] * inv, v[1] * inv, v[2] * inv]
}

/// Python's `max(lo, min(hi, x))` (a NaN comes out `hi`).
fn py_clamp(x: f64, lo: f64, hi: f64) -> f64 {
    let m = if x < hi { x } else { hi };
    if lo < m {
        m
    } else {
        lo
    }
}

/// `_sound_radius_gain(distance, radius)`: full volume at the source,
/// nothing at the radius.
pub fn radius_gain(distance: f64, radius: f64) -> f64 {
    let distance = if 0.0 < distance { distance } else { 0.0 };
    let radius = if 0.0 < radius { radius } else { 0.0 };
    if radius <= 0.0 || distance >= radius {
        return 0.0;
    }
    1.0 - distance / radius
}

/// `_spatial_sound_mix(position, radius, global)`: `(gain, left, right)`.
pub fn spatial_mix(listener: &Listener, position: Option<[f64; 3]>, radius: f64, global: bool) -> (f64, f64, f64) {
    let Some(source) = position.filter(|_| !global) else {
        return (1.0, 1.0, 1.0);
    };
    let s = source.map(|v| v as f32);
    let d = [s[0] - listener.pos[0], s[1] - listener.pos[1], s[2] - listener.pos[2]];
    let distance = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() as f64;
    let gain = radius_gain(distance, radius);
    if gain <= 0.0 {
        return (0.0, 1.0, 1.0);
    }
    // right = normalize(cross(front, (0, 1, 0))).
    let f = listener.front;
    let right = normalize([-f[2], 0.0, f[0]]);
    let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
    let pan = if flat > 0.0001 {
        let h = normalize([d[0], 0.0, d[2]]);
        (h[0] * right[0] + h[2] * right[2]) as f64
    } else {
        0.0
    };
    let pan = py_clamp(pan, -1.0, 1.0);
    let angle = (pan + 1.0) * (std::f64::consts::PI / 4.0);
    (gain, angle.cos(), angle.sin())
}

/// What `apply_mix` sets on a channel: `Some((left, right))` for a
/// positional sound (`set_volume(left, right)`), `None`'s single volume
/// otherwise (`set_volume(volume)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChannelVolume {
    Mono(f64),
    Stereo(f64, f64),
}

/// `apply_mix(channel, meta)`: the request's volume (clamped to [0, 1])
/// times its kind's volume (music or sound), times the positional gain and
/// pan for a positional sound.
pub fn channel_volume(
    listener: &Listener,
    position: Option<[f64; 3]>,
    radius: f64,
    global: bool,
    volume: f64,
    kind_volume: f64,
) -> ChannelVolume {
    let (gain, left, right) = spatial_mix(listener, position, radius, global);
    let volume = py_clamp(volume, 0.0, 1.0) * py_clamp(kind_volume, 0.0, 1.0);
    if position.is_some() && !global {
        ChannelVolume::Stereo(volume * gain * left, volume * gain * right)
    } else {
        ChannelVolume::Mono(volume)
    }
}

impl ChannelVolume {
    /// The gains pygame applies: `set_volume(v)` is `Mix_Volume(int(v *
    /// 128))` on both sides; `set_volume(l, r)` is `Mix_SetPanning(int(l *
    /// 255), int(r * 255))` at full channel volume (pygame's `chan_set_volume`).
    pub fn gains(self) -> [f32; 2] {
        // `(int)(float)`: truncation of the float32 product, clamped to the
        // C types' range.
        fn step(v: f64, scale: f32, max: f32) -> f32 {
            let x = (v as f32 * scale).trunc();
            x.clamp(0.0, max) / max
        }
        match self {
            ChannelVolume::Mono(v) => {
                let g = step(v, 128.0, 128.0);
                [g, g]
            }
            ChannelVolume::Stereo(l, r) => [step(l, 255.0, 255.0), step(r, 255.0, 255.0)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falloff_is_linear_to_the_radius() {
        assert_eq!(radius_gain(0.0, 512.0), 1.0);
        assert_eq!(radius_gain(256.0, 512.0), 0.5);
        assert_eq!(radius_gain(512.0, 512.0), 0.0);
        assert_eq!(radius_gain(-5.0, 100.0), 1.0);
        assert_eq!(radius_gain(1.0, 0.0), 0.0);
    }

    #[test]
    fn a_sound_on_the_right_is_louder_on_the_right() {
        // Facing -z (yaw -90): +x is to the right.
        let l = Listener { pos: [0.0; 3], front: front_from_yaw_pitch(-90.0, 0.0) };
        let (g, left, right) = spatial_mix(&l, Some([100.0, 0.0, 0.0]), 512.0, false);
        assert!((g - (1.0 - 100.0 / 512.0)).abs() < 1e-6);
        assert!(right > 0.99 && left < 1e-6, "{left} {right}");
        assert_eq!(spatial_mix(&l, Some([100.0, 0.0, 0.0]), 512.0, true), (1.0, 1.0, 1.0));
        assert_eq!(spatial_mix(&l, None, 512.0, false), (1.0, 1.0, 1.0));
        // Straight above: no pan, equal power.
        let (_, a, b) = spatial_mix(&l, Some([0.0, 50.0, 0.0]), 512.0, false);
        assert!((a - b).abs() < 1e-12);
    }

    #[test]
    fn a_channel_has_its_sounds_volume_its_kinds_and_its_place() {
        let l = Listener { pos: [0.0; 3], front: front_from_yaw_pitch(-90.0, 0.0) };
        let at = |global, volume, kind| channel_volume(&l, Some([0.0, 0.0, -256.0]), 512.0, global, volume, kind);
        // Straight ahead, half way to the radius: half as loud, in the middle.
        let ChannelVolume::Stereo(left, right) = at(false, 0.5, 0.8) else { panic!() };
        assert!((left - right).abs() < 1e-6);
        assert!((left - 0.5 * 0.8 * 0.5 * 0.5f64.sqrt()).abs() < 1e-6, "{left}");
        assert_eq!(at(true, 0.5, 0.8), ChannelVolume::Mono(0.4));
        assert_eq!(channel_volume(&l, None, 512.0, false, 7.0, -1.0), ChannelVolume::Mono(0.0));
        // Out of earshot.
        assert_eq!(channel_volume(&l, Some([0.0, 0.0, 600.0]), 512.0, false, 1.0, 1.0), ChannelVolume::Stereo(0.0, 0.0));
    }

    #[test]
    fn pygame_steps_the_volumes() {
        assert_eq!(ChannelVolume::Mono(1.0).gains(), [1.0, 1.0]);
        assert_eq!(ChannelVolume::Mono(0.5).gains(), [0.5, 0.5]);
        assert_eq!(ChannelVolume::Mono(0.999).gains(), [127.0 / 128.0; 2]);
        assert_eq!(ChannelVolume::Stereo(1.0, 0.0).gains(), [1.0, 0.0]);
        assert_eq!(ChannelVolume::Stereo(0.5, 0.25).gains(), [127.0 / 255.0, 63.0 / 255.0]);
    }
}
