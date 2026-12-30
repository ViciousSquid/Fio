//! `engine/monster_facing.py` and `monster_alert.set_angle`: a monster's
//! heading in degrees (0 = +Z, 90 = +X), journalled only on change.

use fio_json::Value;
use fio_math::det;
use fio_world::{Handle, World};

use crate::props::{degrees, get_f64_or, py_mod};

fn angle_of(world: &World, h: Handle) -> Option<f64> {
    let r = world.things.row(h)?;
    Some(get_f64_or(&world.things.props[r], "angle", 0.0))
}

fn write_if_turned(world: &mut World, h: Handle, angle: f64) -> bool {
    let turned = angle_of(world, h).is_some_and(|previous| differs(previous, angle));
    if turned {
        world.set_thing_property(h, "angle", Value::Float(angle));
    }
    turned
}

fn differs(previous: f64, angle: f64) -> bool {
    (py_mod(angle - previous + 180.0, 360.0) - 180.0).abs() > 1e-4
}

/// The heading of the vector (`x`, `z`), if it has one.
pub(crate) fn heading(x: f64, z: f64) -> Option<f64> {
    let none = !(x.is_finite() && z.is_finite()) || x * x + z * z < 1e-12;
    (!none).then(|| py_mod(degrees(det::atan2(x, z)), 360.0))
}

/// The angle [`face_direction`] writes for a monster at `previous`, if any.
pub(crate) fn turned_to(previous: f64, x: f64, z: f64) -> Option<f64> {
    heading(x, z).filter(|&angle| differs(previous, angle))
}

/// `face_direction(thing, direction)`: face a horizontal vector, keeping the
/// heading at rest. `x`, `z` are the vector's components as Python floats.
pub fn face_direction(world: &mut World, h: Handle, x: f64, z: f64) -> bool {
    heading(x, z).is_some_and(|angle| write_if_turned(world, h, angle))
}

/// The angle [`set_angle`] writes, likewise.
pub(crate) fn turned(previous: f64, angle: f64) -> Option<f64> {
    Some(py_mod(angle, 360.0)).filter(|&angle| differs(previous, angle))
}

/// `set_angle(monster, angle)`.
pub fn set_angle(world: &mut World, h: Handle, angle: f64) -> bool {
    write_if_turned(world, h, py_mod(angle, 360.0))
}

/// `view_rotations(positions, angles, camera)`: zero-based view index of an
/// eight-view sprite (front for overhead / coincident views).
pub fn view_rotation(pos: [f64; 3], angle: f64, camera: [f64; 3]) -> i64 {
    let dx = camera[0] - pos[0];
    let dz = camera[2] - pos[2];
    if dx * dx + dz * dz < 1e-12 {
        return 0;
    }
    let bearing = degrees(det::atan2(dx, dz));
    let relative = bearing - angle;
    ((relative + 22.5) / 45.0).floor().rem_euclid(8.0) as i64
}

/// `rotation_filename(filename, rotation)`.
pub fn rotation_filename(filename: &str, rotation: i64) -> String {
    let (stem, ext) = match filename.rfind('.') {
        Some(i) if i > filename.rfind('/').map_or(0, |s| s + 1) => (&filename[..i], &filename[i..]),
        _ => (filename, ""),
    };
    let b = stem.as_bytes();
    let stem = if b.len() >= 2 && b[b.len() - 2] == b'_' && (b'1'..=b'8').contains(&b[b.len() - 1])
    {
        &stem[..stem.len() - 2]
    } else {
        stem
    };
    format!("{stem}_{rotation}{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_filenames() {
        assert_eq!(rotation_filename("idle.png", 3), "idle_3.png");
        assert_eq!(rotation_filename("dir/idle_5.png", 1), "dir/idle_1.png");
        assert_eq!(rotation_filename("idle", 2), "idle_2");
    }

    #[test]
    fn view_rotation_front_and_back() {
        // Facing +Z (0 degrees), camera in front (+Z): front view 0.
        assert_eq!(view_rotation([0.0; 3], 0.0, [0.0, 0.0, 100.0]), 0);
        assert_eq!(view_rotation([0.0; 3], 0.0, [0.0, 0.0, -100.0]), 4);
        assert_eq!(view_rotation([0.0; 3], 0.0, [100.0, 0.0, 0.0]), 2);
        assert_eq!(view_rotation([0.0; 3], 0.0, [0.0, 50.0, 0.0]), 0);
    }
}
