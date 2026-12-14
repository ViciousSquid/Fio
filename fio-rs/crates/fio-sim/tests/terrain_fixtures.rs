//! The terrain height function against Python's, bit for bit.
//!
//! `diff/fixtures/terrain/heights.json` is written by
//! `diff/python/emit_terrain_fixtures.py`: NumPy's legacy permutation
//! tables for a few seeds, and for a spread of `terrain_data` records
//! (the shipped streamed map's, every biome preset, one with every
//! feature, sculpt and cutters, a resized one, damaged fields) what
//! `Terrain.get_height_at_safe` answers with no chunk built.

use std::path::PathBuf;

use fio_json::Value;
use fio_sim::terrain::{PerlinNoise, Terrain};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture() -> Value {
    let path = root().join("diff/fixtures/terrain/heights.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn permutation_tables_are_numpys() {
    let fx = fixture();
    let mut seen = 0;
    for (seed, want) in fx.get("perm").and_then(Value::as_object).unwrap().iter() {
        let noise = PerlinNoise::new(seed.parse::<u32>().unwrap());
        let want: Vec<u16> = want
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as u16)
            .collect();
        assert_eq!(noise.permutation(), &want[..], "seed {seed}");
        seen += 1;
    }
    assert!(seen >= 5);
}

#[test]
fn heights_match_python_bit_for_bit() {
    let fx = fixture();
    let (mut cases, mut points) = (0, 0);
    for case in fx.get("cases").and_then(Value::as_array).unwrap() {
        let name = case.get("name").and_then(Value::as_str).unwrap();
        let data = match case.get("map").and_then(Value::as_str) {
            Some(map) => {
                let doc =
                    fio_json::parse_bytes(&std::fs::read(root().join("..").join(map)).unwrap())
                        .unwrap();
                doc.get("terrain_data")
                    .and_then(Value::as_object)
                    .unwrap()
                    .clone()
            }
            None => case
                .get("terrain_data")
                .and_then(Value::as_object)
                .unwrap()
                .clone(),
        };
        let mut terrain = Terrain::from_dict(&data).unwrap_or_else(|| panic!("{name}: not loaded"));
        if let Some(e) = case.get("extent").and_then(Value::as_array) {
            let e: Vec<f64> = e.iter().map(|v| v.as_f64().unwrap()).collect();
            terrain.set_world_extent(e[0], e[1], e[2], e[3]);
        }
        let bounds: Vec<i64> = case
            .get("bounds")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as i64)
            .collect();
        assert_eq!(
            [
                terrain.min_chunk_x,
                terrain.max_chunk_x,
                terrain.min_chunk_z,
                terrain.max_chunk_z
            ],
            bounds[..],
            "{name}: bounds"
        );
        assert_eq!(
            fio_physics::Terrain::is_solid(&terrain),
            case.get("solid").is_some_and(Value::truthy),
            "{name}: solid"
        );
        let pts = case.get("points").and_then(Value::as_array).unwrap();
        let heights = case.get("heights").and_then(Value::as_array).unwrap();
        for (p, want) in pts.iter().zip(heights) {
            let p = p.as_array().unwrap();
            let (x, z) = (p[0].as_f64().unwrap(), p[1].as_f64().unwrap());
            let got = terrain.height_at_safe(x, z).map(f64::to_bits);
            let want = want.as_f64().map(f64::to_bits);
            assert_eq!(
                got,
                want,
                "{name}: height at ({x}, {z}): rust {:?}",
                terrain.height_at_safe(x, z)
            );
            points += 1;
        }
        cases += 1;
    }
    assert!(
        cases >= 15 && points > 1000,
        "{cases} cases, {points} points"
    );
}
