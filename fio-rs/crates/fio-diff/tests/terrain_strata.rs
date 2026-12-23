//! Strata walls round a Blocks terrain (Rust-only; `strata_blocks`).

use fio_json::Value;
use fio_sim::terrain::{edit, TerrainSet};

fn map() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../maps/Terrain_Test_medium.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn with(on: bool) -> Value {
    let mut map = map();
    let data = map.as_object_mut().unwrap().get_mut("terrain_data").unwrap();
    edit::set_appearance(data.as_object_mut().unwrap(), vec![("strata_blocks", Value::Bool(on))]);
    map
}

fn set(map: &Value) -> TerrainSet {
    TerrainSet::from_level(&fio_diff::load_world_doc(map).unwrap()).unwrap()
}

#[test]
fn blocks_take_strata_only_when_asked() {
    let look = |m: &Value| m.get("terrain_data").unwrap().get("appearance").unwrap().clone();
    // `strata` is on in both, as Python saves it: it says nothing of blocks.
    assert_eq!(look(&with(false)).get("strata"), Some(&Value::Bool(true)));
    assert_eq!(look(&with(false)).get("strata_blocks"), None);
    assert_eq!(look(&with(true)).get("strata_blocks"), Some(&Value::Bool(true)));
    // The shipped map shows them.
    assert_eq!(look(&map()).get("strata_blocks"), Some(&Value::Bool(true)));

    let off = set(&with(false));
    let on = set(&with(true));
    let (f_off, f_on) = (off.frames(), on.frames());
    assert!(f_off[0].skirt.is_none());
    let foot = f_on[0].skirt.as_ref().unwrap().floor;
    let (a, b) = (&off.terrains[0], &on.terrains[0]);
    // In the middle nothing changes; at the edge the walls alone do.
    let mid = (0, 0);
    let plain = a.block_mesh(mid, f_off[0].range, None);
    assert_eq!(plain, b.block_mesh(mid, f_on[0].range, Some(foot)));
    assert_eq!(plain.1, 0);
    let corner = (a.max_chunk_x, a.max_chunk_z);
    let (was, none) = a.block_mesh(corner, f_off[0].range, None);
    let (now, cliffs) = b.block_mesh(corner, f_on[0].range, Some(foot));
    assert_eq!((none, was.len()), (0, now.len()));
    let (land, walls) = now.split_at(now.len() - cliffs as usize);
    let r = b.rect();
    assert!(!walls.is_empty());
    for v in walls {
        assert!(v[0] as f64 >= r[1] - 1.0 || v[2] as f64 >= r[3] - 1.0, "not at the edge: {v:?}");
        // Upright, from the foot to its column's top.
        assert_eq!(v[4], 0.0);
        assert!(v[1] == foot as f32 || v[1] == v[12], "{v:?}");
    }
    assert!(land.iter().all(|v| v[1] > foot as f32));
}
