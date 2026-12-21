//! A brush that is a physics object (`engine/physics/brush_body.py`): its
//! settings, its mass (volume times density) and the body properties Soma
//! reads. `prepare` / `release` (the play-time keys) belong to the session
//! and are not here: in Rust the world's record is not a scratchpad.

use fio_geometry::brush::{local_convex, Solver};
use fio_json::{Map, Value};

use crate::rules::{MIN_MASS as RULES_MIN_MASS, STANDARD_MASS};

pub const FLAG: &str = "is_physics";
pub const UNIT_VOLUME: f64 = 64.0 * 64.0 * 64.0;
pub const UNIT_MASS: f64 = STANDARD_MASS;
pub const MIN_MASS: f64 = RULES_MIN_MASS;
/// Keys play puts on a physics brush while Soma has it.
pub const PLAY_KEYS: [&str; 3] = ["_physics_body", "_physics_entity", "_body_geometry"];

/// `DEFAULTS`, in order.
pub fn defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("physics_density", Value::Float(1.0)),
        ("physics_collision", Value::Str("mesh".into())),
        ("physics_solid", Value::Bool(true)),
        ("physics_gravity", Value::Bool(true)),
        ("physics_friction", Value::Float(0.55)),
        ("physics_bounciness", Value::Float(0.0)),
        ("physics_linear_damping", Value::Float(0.08)),
        ("physics_angular_damping", Value::Float(0.12)),
        ("physics_rolls", Value::Bool(false)),
        ("physics_topples", Value::Bool(false)),
    ]
}

/// The carry settings [`make`] gives a brush made prop_physics, with a
/// prop_physics's names, values and meaning: carryable, as a newly placed
/// prop_physics is (`PROP_PHYSICS_DEFAULTS`), the rest
/// `PHYSICS_SETTING_DEFAULTS`. Rust-only (owner, 2026-12-21: "a
/// prop_physics is a prop_physics"): Python never carries a brush. A brush
/// without them (a map saved before) is not carryable, as a Prop without
/// `carry_enabled` is not (`prop_runtime`'s `get('carry_enabled', False)`).
pub fn carry_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("carry_enabled", Value::Bool(true)),
        ("carry_reach", Value::Float(110.0)),
        ("carry_distance", Value::Float(55.0)),
        ("carry_offset", Value::vec3([0.0, -6.0, 0.0])),
        ("drop_velocity", Value::Float(0.0)),
        ("drop_angular_velocity", Value::vec3([0.0, 0.0, 0.0])),
    ]
}

pub fn is_physics_brush(brush: &Map) -> bool {
    brush.get(FLAG).is_some_and(Value::truthy)
}

/// `make(brush)`: keeps settings already set. Its carry settings too
/// ([`carry_defaults`]).
pub fn make(brush: &mut Map) {
    brush.insert(FLAG, Value::Bool(true));
    for (k, v) in defaults().into_iter().chain(carry_defaults()) {
        if !brush.contains_key(k) {
            brush.insert(k, v);
        }
    }
}

/// `unmake(brush)`, the carry settings going too.
pub fn unmake(brush: &mut Map) {
    brush.remove(FLAG);
    for (k, _) in defaults() {
        brush.remove(k);
    }
    for k in fio_geometry::kinds::CARRY_KEYS {
        brush.remove(k);
    }
}

/// `setting(brush, key)`: the brush's value, or the default when absent/None.
pub fn setting(brush: &Map, key: &str) -> Value {
    match brush.get(key) {
        Some(v) if !v.is_null() => v.clone(),
        _ => defaults()
            .into_iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v)
            .unwrap_or(Value::Null),
    }
}

/// `_number(value, default)`: `float(value)` when finite.
fn number(v: &Value, default: f64) -> f64 {
    match fio_geometry::py::py_float(v) {
        Some(x) if x.is_finite() => x,
        _ => default,
    }
}

/// `volume(brush)`: the clipped shape's volume, or the box's.
pub fn volume(brush: &Map, solver: &dyn Solver) -> f64 {
    if let Some(convex) = local_convex(brush, solver).filter(|c| c.is_valid()) {
        let verts = convex.verts();
        // verts.mean(axis=0): NumPy's pairwise sum is sequential below 8 rows
        // per block; vertex counts here stay well inside one unrolled block
        // for typical brushes, and the volume is a sum of triangle terms
        // whose rounding the tests allow for.
        let n = verts.len() as f64;
        let mut c = [0.0f64; 3];
        for v in verts {
            c[0] += v.x;
            c[1] += v.y;
            c[2] += v.z;
        }
        let c = [c[0] / n, c[1] / n, c[2] / n];
        let sub = |i: u32| {
            let p = verts[i as usize];
            [p.x - c[0], p.y - c[1], p.z - c[2]]
        };
        let mut total = 0.0f64;
        for f in 0..convex.mesh.face_count() {
            let ring = convex.mesh.ring(f);
            if ring.len() < 3 {
                continue;
            }
            let a = sub(ring[0]);
            for k in 1..ring.len() - 1 {
                let b = sub(ring[k]);
                let d = sub(ring[k + 1]);
                total += (a[0] * (b[1] * d[2] - b[2] * d[1]) - a[1] * (b[0] * d[2] - b[2] * d[0])
                    + a[2] * (b[0] * d[1] - b[1] * d[0]))
                    .abs();
            }
        }
        return total / 6.0;
    }
    let size = brush
        .get("size")
        .filter(|v| v.truthy())
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| fio_geometry::py::py_float(x).unwrap_or(0.0))
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| vec![64.0, 64.0, 64.0]);
    (size.first().copied().unwrap_or(0.0)
        * size.get(1).copied().unwrap_or(0.0)
        * size.get(2).copied().unwrap_or(0.0))
    .abs()
}

/// `mass(brush)`: kilograms, volume times density.
pub fn mass(brush: &Map, solver: &dyn Solver) -> f64 {
    let density = crate::rules::py_max(0.0, number(&setting(brush, "physics_density"), 1.0));
    crate::rules::py_max(
        MIN_MASS,
        density * UNIT_MASS * volume(brush, solver) / UNIT_VOLUME,
    )
}

/// `set_mass(brush, value)`: the density that gives `value` kg at this size.
pub fn set_mass(brush: &mut Map, value: &Value, solver: &dyn Solver) {
    let size = UNIT_MASS * volume(brush, solver) / UNIT_VOLUME;
    if size <= 0.0 {
        return;
    }
    let m = crate::rules::py_max(MIN_MASS, number(value, UNIT_MASS));
    brush.insert("physics_density", Value::Float(m / size));
}

/// `body_properties(brush)`: what Soma reads for the body.
pub fn body_properties(brush: &Map, solver: &dyn Solver) -> Map {
    let collision = fio_geometry::py::py_str(&setting(brush, "physics_collision")).to_lowercase();
    let mut m = Map::new();
    m.insert("type", Value::Str("prop_physics".into()));
    m.insert("physics_enabled", Value::Bool(true));
    m.insert("mass", Value::Float(mass(brush, solver)));
    m.insert(
        "no_collision",
        Value::Bool(!setting(brush, "physics_solid").truthy()),
    );
    m.insert(
        "gravity",
        Value::Bool(setting(brush, "physics_gravity").truthy()),
    );
    m.insert(
        "friction",
        Value::Float(number(&setting(brush, "physics_friction"), 0.55)),
    );
    m.insert(
        "bounciness",
        Value::Float(number(&setting(brush, "physics_bounciness"), 0.0)),
    );
    m.insert(
        "linear_damping",
        Value::Float(number(&setting(brush, "physics_linear_damping"), 0.08)),
    );
    m.insert(
        "angular_damping",
        Value::Float(number(&setting(brush, "physics_angular_damping"), 0.12)),
    );
    m.insert(
        "rolls",
        Value::Bool(setting(brush, "physics_rolls").truthy()),
    );
    m.insert(
        "topples",
        Value::Bool(setting(brush, "physics_topples").truthy()),
    );
    m.insert(
        "collision_shape",
        Value::Str(if collision == "aabb" { "aabb" } else { "mesh" }.into()),
    );
    m.insert(
        "rotation",
        Value::Array(vec![
            Value::Float(0.0),
            Value::Float(0.0),
            Value::Float(0.0),
        ]),
    );
    m.insert("brush_body", Value::Bool(true));
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_geometry::Solve;
    use fio_math::det;
    use fio_math::DVec3;

    fn crate_brush(size: [f64; 3]) -> Map {
        let mut b = Map::new();
        b.insert("pos", Value::vec3([0.0, 32.0, 0.0]));
        b.insert("size", Value::vec3(size));
        make(&mut b);
        b
    }

    fn close(a: f64, b: f64, rel: f64) -> bool {
        (a - b).abs() <= rel * b.abs().max(1e-12)
    }

    // tests/physics/test_brush_body.py::test_make_and_unmake_leave_a_plain_brush_as_it_was
    #[test]
    fn make_and_unmake_round_trip() {
        let mut b = Map::new();
        b.insert("pos", Value::vec3([0.0, 32.0, 0.0]));
        let plain = b.clone();
        make(&mut b);
        assert!(is_physics_brush(&b));
        for (k, v) in defaults() {
            assert_eq!(b.get(k), Some(&v));
        }
        // Carryable, as a newly placed prop_physics (Rust-only).
        for (k, v) in carry_defaults() {
            assert_eq!(b.get(k), Some(&v));
        }
        let keys: Vec<&str> = carry_defaults().into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, fio_geometry::kinds::CARRY_KEYS);
        unmake(&mut b);
        assert_eq!(b, plain);
    }

    // test_make_keeps_settings_already_set
    #[test]
    fn make_keeps_settings() {
        let mut b = Map::new();
        b.insert("physics_density", Value::Float(3.0));
        make(&mut b);
        assert_eq!(b.get("physics_density"), Some(&Value::Float(3.0)));
    }

    // test_a_64_unit_cube_of_density_one_weighs_20_kg, test_mass_scales_with_the_brushs_size,
    // test_even_a_tiny_brush_has_some_mass
    #[test]
    fn mass_is_volume_times_density() {
        assert!(close(mass(&crate_brush([64.0; 3]), &Solve), 20.0, 1e-9));
        assert!(close(mass(&crate_brush([32.0; 3]), &Solve), 2.5, 1e-9));
        assert!(close(
            mass(&crate_brush([128.0, 64.0, 64.0]), &Solve),
            40.0,
            1e-9
        ));
        assert_eq!(mass(&crate_brush([1.0; 3]), &Solve), MIN_MASS);
    }

    // test_setting_80_kg_on_the_standard_cube_makes_it_four_times_as_dense,
    // test_a_mass_set_by_hand_goes_on_scaling_with_the_brush
    #[test]
    fn set_mass_sets_density() {
        let mut b = crate_brush([64.0; 3]);
        set_mass(&mut b, &Value::Float(80.0), &Solve);
        assert!(close(
            b.get("physics_density").unwrap().as_f64().unwrap(),
            4.0,
            1e-9
        ));
        let mut b = crate_brush([64.0; 3]);
        set_mass(&mut b, &Value::Float(100.0), &Solve);
        b.insert("size", Value::vec3([128.0, 64.0, 64.0]));
        assert!(close(mass(&b, &Solve), 200.0, 1e-9));
    }

    // test_a_clipped_brush_weighs_what_is_left_of_it
    #[test]
    fn clipped_brush_weighs_what_is_left() {
        let mut b = crate_brush([64.0; 3]);
        let n = DVec3::new(1.0, 1.0, 0.0);
        let n = n / n.length();
        // Python: clip_offset = 32 / sqrt(2) with the unit normal: the plane
        // through the cube's centre (0, 32, 0).
        assert!(fio_geometry::clip_brush(
            &mut b,
            n,
            32.0 / 2f64.sqrt(),
            false,
            None,
            None
        ));
        assert!(close(volume(&b, &Solve), det::powi(64.0f64, 3) / 2.0, 1e-3));
        assert!(close(mass(&b, &Solve), 10.0, 1e-3));
    }

    // test_the_body_takes_the_brushs_settings
    #[test]
    fn body_properties_follow_settings() {
        for (collision, shape) in [
            ("mesh", "mesh"),
            ("aabb", "aabb"),
            ("AABB", "aabb"),
            ("nonsense", "mesh"),
        ] {
            let mut b = crate_brush([64.0; 3]);
            b.insert("physics_collision", Value::Str(collision.into()));
            b.insert("physics_solid", Value::Bool(false));
            b.insert("physics_friction", Value::Float(0.2));
            b.insert("physics_gravity", Value::Bool(false));
            let p = body_properties(&b, &Solve);
            assert_eq!(p.get("type").unwrap().as_str(), Some("prop_physics"));
            assert_eq!(p.get("collision_shape").unwrap().as_str(), Some(shape));
            assert!(p.get("no_collision").unwrap().truthy());
            assert!(!p.get("gravity").unwrap().truthy());
            assert!(close(
                p.get("friction").unwrap().as_f64().unwrap(),
                0.2,
                1e-12
            ));
            assert!(close(p.get("mass").unwrap().as_f64().unwrap(), 20.0, 1e-9));
        }
    }
}
