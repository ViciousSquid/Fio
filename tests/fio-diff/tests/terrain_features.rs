//! The terrain in Play against Python's, bit for bit.
//!
//! `tests/diff/fixtures/terrain/features.json` is written by
//! `diff/python/emit_terrain_feature_fixtures.py`: for every shipped map
//! with terrain, and for records using each feature the shipped maps do
//! not (heightmap blobs of each type, sculpt tiles, every terrace mode,
//! several terrains apart, welded, overlapping, filled over a Big World
//! with holes), what the map's collision terrain answers at ~425 points a
//! terrain -- the scalar query (the player's), the batch query (physics
//! bodies') -- and the low end of its height range (the kill height's).
//!
//! Every height is bit-exact with glibc's rounding of the transcendental
//! functions (`--features platform-libm`: the noise's `pow`, the weld's
//! `sin` and `hypot`). With the portable maths a few scalar heights differ
//! in their last bits (a handful of ~21000 points), so without the feature a value
//! is held to 4 `float64` ulps, or one `float32` ulp for a `float32` one.

use fio_diff::{load_world, load_world_doc, workspace_root};
use fio_json::{Map, Value};
use fio_sim::terrain::TerrainSet;

fn fixture() -> Value {
    let path = workspace_root().join("tests/diff/fixtures/terrain/features.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn set_of(case: &Value) -> TerrainSet {
    let world = match case.get("map").and_then(Value::as_str) {
        Some(map) => load_world(&workspace_root().join(map)).unwrap(),
        None => {
            let records = case.get("records").and_then(Value::as_array).unwrap();
            let mut doc = Map::new();
            doc.insert("brushes", Value::Array(vec![]));
            doc.insert("things", Value::Array(vec![]));
            doc.insert("terrain_data", records[0].clone());
            if records.len() > 1 {
                doc.insert("additional_terrains", Value::Array(records[1..].to_vec()));
            }
            load_world_doc(&Value::Object(doc)).unwrap()
        }
    };
    let mut set = TerrainSet::from_level(&world).expect("the map's terrain");
    if let Some(e) = case.get("extent").and_then(Value::as_array) {
        set.fill_world([f(&e[0]), f(&e[1]), f(&e[2]), f(&e[3])]);
    }
    set
}

/// Equal to the bit, or (`loose`) within 4 `float64` ulps or one
/// `float32` ulp.
fn close(got: f64, want: f64, loose: bool) -> bool {
    if got.to_bits() == want.to_bits() {
        return true;
    }
    if !loose || !got.is_finite() || !want.is_finite() || got.signum() != want.signum() {
        return false;
    }
    let ulps64 = (got.to_bits() as i64 - want.to_bits() as i64).abs();
    let (g, w) = (got as f32, want as f32);
    let ulps32 = (g.to_bits() as i64 - w.to_bits() as i64).abs();
    ulps64 <= 4 || (ulps32 <= 1 && g as f64 == got && w as f64 == want)
}

#[test]
fn terrain_heights_match_python() {
    let fx = fixture();
    let exact = cfg!(feature = "platform-libm");
    let (mut cases, mut points, mut loose_hits) = (0, 0, 0);
    let mut failures = Vec::new();
    for case in fx.get("cases").and_then(Value::as_array).unwrap() {
        let name = case.get("name").and_then(Value::as_str).unwrap();
        let set = set_of(case);
        let bounds: Vec<[i64; 4]> = set
            .terrains
            .iter()
            .map(|t| [t.min_chunk_x, t.max_chunk_x, t.min_chunk_z, t.max_chunk_z])
            .collect();
        let want_bounds: Vec<[i64; 4]> = case
            .get("bounds")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|b| {
                let b = b.as_array().unwrap();
                [0, 1, 2, 3].map(|k| f(&b[k]) as i64)
            })
            .collect();
        assert_eq!(bounds, want_bounds, "{name}: bounds");
        let welded: Vec<usize> = case
            .get("welded")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|v| f(v) as usize)
            .collect();
        assert_eq!(set.welded_counts(), welded, "{name}: welded");
        assert_eq!(
            set.is_solid(),
            case.get("solid").is_some_and(Value::truthy),
            "{name}: solid"
        );
        let want_kill = case.get("kill_low").and_then(Value::as_f64);
        assert_eq!(
            set.kill_low().map(f64::to_bits),
            want_kill.map(f64::to_bits),
            "{name}: kill low {:?}",
            set.kill_low()
        );
        let loose = !exact;
        let pts = case.get("points").and_then(Value::as_array).unwrap();
        let scalar = case.get("scalar").and_then(Value::as_array).unwrap();
        let batch = case.get("batch").and_then(Value::as_array).unwrap();
        for ((p, s), b) in pts.iter().zip(scalar).zip(batch) {
            let p = p.as_array().unwrap();
            let (x, z) = (f(&p[0]), f(&p[1]));
            let got = set.height_at_safe(x, z);
            let ok = match (got, s.as_f64()) {
                (None, None) => true,
                (Some(g), Some(w)) => close(g, w, loose),
                _ => false,
            };
            if !ok {
                failures.push(format!(
                    "{name}: scalar at ({x}, {z}): rust {got:?}, python {s:?}"
                ));
            } else if got.is_some() && got.map(f64::to_bits) != s.as_f64().map(f64::to_bits) {
                loose_hits += 1;
            }
            let got = set.height_in_batch(x, z);
            let ok = match b.as_f64() {
                None => got.is_nan(),
                Some(w) => close(got, w, loose),
            };
            if !ok {
                failures.push(format!(
                    "{name}: batch at ({x}, {z}): rust {got}, python {b:?}"
                ));
            } else if b.as_f64().is_some_and(|w| w.to_bits() != got.to_bits()) {
                loose_hits += 1;
            }
            points += 1;
        }
        cases += 1;
    }
    assert!(
        failures.is_empty(),
        "{} mismatches, first:\n{}",
        failures.len(),
        failures[..failures.len().min(20)].join("\n")
    );
    if exact {
        assert_eq!(loose_hits, 0);
    } else {
        assert!(loose_hits < 50, "{loose_hits} heights not bit-exact");
    }
    assert!(
        cases >= 35 && points > 20000,
        "{cases} cases, {points} points"
    );
}
