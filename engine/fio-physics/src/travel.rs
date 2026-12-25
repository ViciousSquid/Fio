//! Where a mover's or door's travel can take it (`mover_table.travel_range`):
//! the grid files a dynamic brush under every cell its travel reaches, from
//! the authored parameters alone, before any mover table has a row for it.

use fio_geometry::brush::Solver;
use fio_geometry::placement::authored_box;
use fio_json::{Map, Value};

/// `CARRIED_TRAVEL_KEY` (a model carried by a group's mover).
pub const CARRIED_TRAVEL_KEY: &str = "_carried_travel";
/// `SWING_ANGLE_RANGE`.
pub const SWING_ANGLE_RANGE: (f64, f64) = (1.0, 179.0);

/// `(lo, hi, turns, reach)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Travel {
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    pub turns: bool,
    pub reach: [f64; 3],
}

fn num(v: &Value) -> Option<f64> {
    fio_geometry::py::py_float(v)
}

/// `DOOR_DIRECTION_MAP`.
pub fn door_direction(name: &str) -> Option<[f64; 3]> {
    Some(match name {
        "up" => [0.0, 1.0, 0.0],
        "down" => [0.0, -1.0, 0.0],
        "north" => [0.0, 0.0, 1.0],
        "south" => [0.0, 0.0, -1.0],
        "east" => [1.0, 0.0, 0.0],
        "west" => [-1.0, 0.0, 0.0],
        _ => return None,
    })
}

/// The way a sliding door opens: by its name, or a way of its own
/// (`[x, y, z]`, of any length; Rust only). Up, where it says neither.
pub fn door_way(rec: &Map) -> [f64; 3] {
    const UP: [f64; 3] = [0.0, 1.0, 0.0];
    match rec.get("door_direction") {
        None => UP,
        Some(own @ Value::Array(_)) => {
            let way = unit_direction(own);
            let is_one = way.iter().all(|v| v.is_finite()) && way != [0.0; 3];
            if is_one {
                way
            } else {
                UP
            }
        }
        Some(name) => door_direction(&fio_geometry::py::py_str(name)).unwrap_or(UP),
    }
}

/// `_unit_direction(raw)`: `d / np.linalg.norm(d)` when non-zero.
pub fn unit_direction(raw: &Value) -> [f64; 3] {
    let a: Vec<f64> = raw
        .as_array()
        .map(|a| a.iter().map(|x| num(x).unwrap_or(0.0)).collect())
        .unwrap_or_default();
    let d = [
        a.first().copied().unwrap_or(0.0),
        a.get(1).copied().unwrap_or(0.0),
        a.get(2).copied().unwrap_or(0.0),
    ];
    // np.linalg.norm of a 3-vector: sqrt(dot(d, d)) (BLAS-free for size 3:
    // sqrt of the sum of squares, summed left to right).
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if length > 0.0 {
        [d[0] / length, d[1] / length, d[2] / length]
    } else {
        d
    }
}

/// `swing_settings(brush)`: `(angle, hinge, side)` of a swinging door.
pub fn swing_settings(rec: &Map) -> Option<(f64, i32, i32)> {
    let mode = rec
        .get("door_mode")
        .filter(|v| v.truthy())
        .map(fio_geometry::py::py_str)
        .unwrap_or_else(|| "slide".into());
    if mode.trim().to_lowercase() != "swing" {
        return None;
    }
    let mut angle = rec
        .get("door_swing_angle")
        .map(|v| num(v).unwrap_or(90.0))
        .unwrap_or(90.0);
    if !angle.is_finite() {
        angle = 90.0;
    }
    let angle = angle.max(SWING_ANGLE_RANGE.0).min(SWING_ANGLE_RANGE.1);
    let hinge_s = rec
        .get("door_hinge")
        .map(fio_geometry::py::py_str)
        .unwrap_or_else(|| "min".into());
    let hinge = if hinge_s.trim().to_lowercase() == "min" {
        -1
    } else {
        1
    };
    let side_s = rec
        .get("door_swing_side")
        .map(fio_geometry::py::py_str)
        .unwrap_or_else(|| "away".into());
    let side = match side_s.trim().to_lowercase().as_str() {
        "positive" => 1,
        "negative" => -1,
        _ => 0,
    };
    Some((angle, hinge, side))
}

fn margin_of<'a>(values: impl Iterator<Item = &'a f64>) -> f64 {
    1.0 + 1e-6
        * values
            .map(|v| v.abs())
            .fold(0.0f64, |m, v| if v > m { v } else { m })
}

/// `travel_range(brush)`.
pub fn travel_range(rec: &Map, solver: &dyn Solver) -> Travel {
    let b = authored_box(rec, solver);
    let origin = [b[0], b[1], b[2]];
    let half = [b[3], b[4], b[5]];
    let radius = (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt();
    if let Some(carried) = rec
        .get(CARRIED_TRAVEL_KEY)
        .filter(|v| !v.is_null())
        .and_then(Value::as_array)
    {
        let low = carried
            .first()
            .and_then(|v| v.as_vec3())
            .unwrap_or([0.0; 3]);
        let high = carried.get(1).and_then(|v| v.as_vec3()).unwrap_or([0.0; 3]);
        let turns = carried.get(2).is_some_and(Value::truthy);
        let ends = [
            [origin[0] + low[0], origin[1] + low[1], origin[2] + low[2]],
            [
                origin[0] + high[0],
                origin[1] + high[1],
                origin[2] + high[2],
            ],
        ];
        let margin = margin_of(ends.iter().flatten());
        let lo = [
            ends[0][0] - margin,
            ends[0][1] - margin,
            ends[0][2] - margin,
        ];
        let hi = [
            ends[1][0] + margin,
            ends[1][1] + margin,
            ends[1][2] + margin,
        ];
        return if turns {
            Travel {
                lo,
                hi,
                turns: true,
                reach: [radius; 3],
            }
        } else {
            Travel {
                lo,
                hi,
                turns: false,
                reach: half,
            }
        };
    }
    let truthy = |k: &str| rec.get(k).is_some_and(Value::truthy);
    if truthy("is_door") && !truthy("is_mover") && swing_settings(rec).is_some() {
        let reach_out = 2.0 * half[0].max(half[2]) + 2.0 * half[0].min(half[2]);
        let margin = margin_of(origin.iter());
        let lo = [
            origin[0] - reach_out - margin,
            origin[1] - margin,
            origin[2] - reach_out - margin,
        ];
        let hi = [
            origin[0] + reach_out + margin,
            origin[1] + margin,
            origin[2] + reach_out + margin,
        ];
        return Travel {
            lo,
            hi,
            turns: true,
            reach: [radius; 3],
        };
    }
    let mut ends = vec![origin];
    if truthy("is_mover") {
        let default_dir = Value::Array(vec![Value::Int(0), Value::Int(1), Value::Int(0)]);
        let direction = unit_direction(rec.get("direction").unwrap_or(&default_dir));
        let distance = rec
            .get("distance")
            .map(|v| num(v).unwrap_or(128.0))
            .unwrap_or(128.0);
        ends.push([
            origin[0] + direction[0] * distance,
            origin[1] + direction[1] * distance,
            origin[2] + direction[2] * distance,
        ]);
    }
    if truthy("is_door") {
        let mut distance = rec
            .get("door_distance")
            .or_else(|| rec.get("distance"))
            .map(|v| num(v).unwrap_or(128.0))
            .unwrap_or(128.0);
        if let Some(lip) = rec.get("door_lip") {
            distance = (distance - num(lip).unwrap_or(0.0)).max(1.0);
        }
        let direction = door_way(rec);
        ends.push([
            origin[0] + direction[0] * distance,
            origin[1] + direction[1] * distance,
            origin[2] + direction[2] * distance,
        ]);
    }
    let margin = margin_of(ends.iter().flatten());
    let mut lo = [0.0; 3];
    let mut hi = [0.0; 3];
    for i in 0..3 {
        lo[i] = ends.iter().map(|e| e[i]).fold(f64::INFINITY, f64::min) - margin;
        hi[i] = ends.iter().map(|e| e[i]).fold(f64::NEG_INFINITY, f64::max) + margin;
    }
    let turns = truthy("is_mover") && truthy("rotate");
    Travel {
        lo,
        hi,
        turns,
        reach: if turns { [radius; 3] } else { half },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_geometry::Solve;
    use fio_json::parse;

    #[test]
    fn a_lift_reaches_its_far_end() {
        let rec = parse(r#"{"pos": [0, 0, 0], "size": [64, 16, 64], "is_mover": true, "direction": [0, 1, 0], "distance": 256}"#).unwrap();
        let t = travel_range(rec.as_object().unwrap(), &Solve);
        assert!(!t.turns);
        assert_eq!(t.reach, [32.0, 8.0, 32.0]);
        let m = 1.0 + 1e-6 * 256.0;
        assert_eq!(t.lo, [-m, -m, -m]);
        assert_eq!(t.hi, [m, 256.0 + m, m]);
    }

    #[test]
    fn a_door_opens_by_name_or_its_own_way() {
        let way = |of: &str| door_way(parse(&format!("{{{of}}}")).unwrap().as_object().unwrap());
        assert_eq!(way(r#""door_direction": "south""#), [0.0, 0.0, -1.0]);
        assert_eq!(way(r#""door_direction": [0, 0, 5]"#), [0.0, 0.0, 1.0]);
        assert_eq!(way(r#""door_direction": [3, 0, -4]"#), [0.6, 0.0, -0.8]);
        for none in [
            "",
            r#""door_direction": "ajar""#,
            r#""door_direction": [0, 0, 0]"#,
            r#""door_direction": []"#,
        ] {
            assert_eq!(way(none), [0.0, 1.0, 0.0], "{none}");
        }
    }

    #[test]
    fn a_door_uses_its_direction_less_its_lip_and_a_spinner_its_radius() {
        let rec = parse(r#"{"pos": [100, 0, 0], "size": [8, 100, 64], "is_door": true, "door_direction": "east", "door_distance": 70, "door_lip": 6}"#).unwrap();
        let t = travel_range(rec.as_object().unwrap(), &Solve);
        assert_eq!(t.hi[0], 164.0 + 1.0 + 1e-6 * 164.0);
        let rec = parse(r#"{"pos": [100, 0, 0], "size": [8, 100, 64], "is_door": true, "door_direction": [3, 0, -4], "door_distance": 50}"#).unwrap();
        let t = travel_range(rec.as_object().unwrap(), &Solve);
        let m = 1.0 + 1e-6 * 130.0;
        assert_eq!(
            (t.lo, t.hi),
            ([100.0 - m, -m, -40.0 - m], [130.0 + m, m, m])
        );
        let rec =
            parse(r#"{"pos": [0, 0, 0], "size": [2, 2, 1], "is_mover": true, "rotate": true}"#)
                .unwrap();
        let t = travel_range(rec.as_object().unwrap(), &Solve);
        assert!(t.turns);
        assert_eq!(t.reach, [1.5; 3]);
    }
}
