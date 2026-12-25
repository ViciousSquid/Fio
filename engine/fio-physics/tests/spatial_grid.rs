//! Ported from tests/spatial/test_spatial_grid.py, test_add_static.py,
//! test_travel_extent_cap.py, test_large_cell_queries.py,
//! tests/physics/test_line_of_sight.py (scalar path + traversal),
//! tests/physics/test_aabb_and_physics.py (grid queries vs reference) and
//! tests/physics/test_slopes_and_terrain.py (the grid's columns).

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use common::*;
use fio_geometry::placement::Runtime;
use fio_geometry::Solve;
use fio_json::Value;
use fio_math::Vec3;
use fio_physics::grid::{aabb_of, MAX_TRAVEL_CELLS, MAX_WALK_CELLS};
use fio_physics::{FlatTerrain, RuntimeTable, SpatialGrid, Still};
use fio_world::spatial::CELL_SIZE;

/// A tiny deterministic generator (the Python tests use seeded RNGs; the
/// properties they check do not depend on which numbers are drawn).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

fn names(world: &fio_world::World, grid: &SpatialGrid, rows: &[u32]) -> Vec<String> {
    rows.iter()
        .map(|&r| name_of(world, grid.handle(r)))
        .collect()
}

// --- Population ----------------------------------------------------------------

// test_spatial_grid.py::test_populate_files_every_solid_brush
#[test]
fn populate_files_every_solid_brush() {
    let mut w = world_of(pillar_grid(4, 4, 600.0, [64.0, 256.0, 64.0]));
    let g = grid_of(&mut w);
    assert_eq!(filed_names(&w, &g).len(), 16);
}

// test_hidden_and_fog_brushes_are_not_solid
#[test]
fn hidden_and_fog_are_not_solid() {
    let mut w = world_of(vec![
        box_brush("solid", [0.0; 3], [64.0; 3], &[]),
        box_brush("hidden", [100.0, 0.0, 0.0], [64.0; 3], &[("hidden", t())]),
        box_brush("fog", [200.0, 0.0, 0.0], [64.0; 3], &[("is_fog", t())]),
    ]);
    let g = grid_of(&mut w);
    assert_eq!(filed_names(&w, &g), BTreeSet::from(["solid".to_string()]));
}

/// `no_collision`: only seen, until it is solid again. A mover's own path
/// and a prop's are as they were.
#[test]
fn a_brush_that_is_only_seen_is_not_solid() {
    let mut w = world_of(vec![
        box_brush("leaf", [0.0; 3], [64.0; 3], &[("no_collision", t())]),
        box_brush(
            "lift",
            [100.0, 0.0, 0.0],
            [64.0; 3],
            &[("no_collision", t()), ("is_mover", t())],
        ),
    ]);
    let g = grid_of(&mut w);
    assert_eq!(filed_names(&w, &g), BTreeSet::from(["lift".to_string()]));
    let leaf = handle(&w, "leaf");
    w.set_brush_field(leaf, "no_collision", Value::Bool(false));
    let g = grid_of(&mut w);
    assert_eq!(filed_names(&w, &g).len(), 2);
}

// test_a_plain_trigger_is_not_solid_but_a_moving_one_is
#[test]
fn plain_trigger_not_solid_moving_one_is() {
    let mut w = world_of(vec![
        box_brush("trigger", [0.0; 3], [64.0; 3], &[("is_trigger", t())]),
        box_brush(
            "moving_trigger",
            [100.0, 0.0, 0.0],
            [64.0; 3],
            &[("is_trigger", t()), ("is_mover", t())],
        ),
        box_brush(
            "door",
            [200.0, 0.0, 0.0],
            [64.0; 3],
            &[("is_trigger", t()), ("is_door", t())],
        ),
    ]);
    let g = grid_of(&mut w);
    assert_eq!(
        filed_names(&w, &g),
        BTreeSet::from(["door".to_string(), "moving_trigger".to_string()])
    );
}

// test_water_is_kept_apart_from_the_solid_brushes
#[test]
fn water_is_kept_apart() {
    let mut w = world_of(vec![box_brush(
        "pool",
        [0.0; 3],
        [256.0, 64.0, 256.0],
        &[("is_water", t())],
    )]);
    let g = grid_of(&mut w);
    assert_eq!(g.water().len(), 1);
    assert_eq!(g.water()[0].handle, handle(&w, "pool"));
    assert!(g.cells().is_empty());
}

// test_a_brush_parked_by_streaming_stays_in_the_collision_grid,
// test_a_brush_the_mapper_hid_stays_out_even_while_parked
#[test]
fn parked_brushes_follow_their_authored_flag() {
    let mut w = world_of(vec![box_brush("parked", [0.0; 3], [64.0; 3], &[])]);
    w.park_brushes([0], true);
    let g = grid_of(&mut w);
    let row = g.row_of(handle(&w, "parked")).unwrap();
    assert!(!g.collider(row).blocks_player);
    assert_eq!(
        g.get_nearby_brushes(0.0, 0.0, 0.0),
        vec![handle(&w, "parked")]
    );
    let mut w = world_of(vec![box_brush(
        "authored_hidden",
        [0.0; 3],
        [64.0; 3],
        &[("hidden", t())],
    )]);
    w.park_brushes([0], true);
    let g = grid_of(&mut w);
    assert!(g.cells().is_empty());
}

/// An I/O Hide takes a brush out of the way of the player at once, and out
/// of the grid when the tick ends (Python's `mark_collision_dirty` and
/// `rebuild_if_dirty`); Show puts it back. One the streaming parks stays.
#[test]
fn a_brush_hidden_in_play_leaves_the_grid_and_a_parked_one_stays() {
    let mut w = world_of(vec![
        box_brush("wall", [0.0; 3], [64.0; 3], &[]),
        box_brush("pool", [200.0, 0.0, 0.0], [64.0; 3], &[("is_water", t())]),
        box_brush("floor", [100.0, 0.0, 0.0], [64.0; 3], &[]),
    ]);
    let mut g = grid_of(&mut w);
    let (wall, pool) = (handle(&w, "wall"), handle(&w, "pool"));
    let filed = g.filing_dump();
    let hide = |w: &mut fio_world::World, hidden: bool| {
        w.set_brush_field(wall, "hidden", Value::Bool(hidden));
        w.set_brush_field(pool, "hidden", Value::Bool(hidden));
    };
    hide(&mut w, true);
    g.sync_in_tick(&mut w, &Still, &Solve);
    assert_eq!(filed_names(&w, &g).len(), 2, "filed until the tick ends");
    assert!(g.water()[0].hidden);
    g.sync(&mut w, &Still, &Solve);
    assert_eq!(filed_names(&w, &g), BTreeSet::from(["floor".to_string()]));
    assert!(g.water().is_empty());
    hide(&mut w, false);
    g.sync(&mut w, &Still, &Solve);
    assert!(g.filing_dump() == filed, "back as it was");
    // Parked: still filed, whatever comes and goes meanwhile.
    let times = g.populations;
    let solid = |g: &SpatialGrid| g.collider(g.row_of(wall).unwrap()).blocks_player;
    let rows = [wall, pool].map(|h| w.brushes.row(h).unwrap());
    w.park_brushes(rows, true);
    g.sync(&mut w, &Still, &Solve);
    assert_eq!(filed_names(&w, &g).len(), 2);
    assert!(!solid(&g) && g.water()[0].hidden, "not there for now");
    w.park_brushes(rows, false);
    g.sync(&mut w, &Still, &Solve);
    assert!(solid(&g) && !g.water()[0].hidden);
    assert!(g.filing_dump() == filed, "back as it was");
    // Written to while it is parked, it is still parked.
    w.park_brushes(rows, true);
    w.set_brush_field(wall, "note", Value::Int(1));
    g.sync(&mut w, &Still, &Solve);
    assert!(!solid(&g));
    let light =
        fio_json::parse(r#"{"type": "light", "pos": [0, 0, 0], "properties": {}}"#).unwrap();
    let light = w.add_thing_record(light.as_object().unwrap());
    g.sync(&mut w, &Still, &Solve);
    w.remove_thing(light);
    g.sync(&mut w, &Still, &Solve);
    assert_eq!(g.populations, times, "a thing is nothing to the grid");
}

/// A solid that stops being one in Play (a game's code or `setprop`), or that
/// lets others through than it did, is filed as a grid made now files it, when
/// the tick ends and with nothing else to have it filed again.
#[test]
fn a_solid_whose_kind_changes_in_play_is_filed_again() {
    let clip = fio_json::parse(r#"{"south": "clip.jpg", "north": "clip.jpg", "west": "clip.jpg", "east": "clip.jpg", "down": "clip.jpg", "top": "clip.jpg"}"#).unwrap();
    for (key, value) in [
        ("is_trigger", t()),
        ("is_fog", t()),
        ("no_collision", t()),
        ("is_water", t()),
        ("textures", clip),
    ] {
        let mut w = world_of(vec![
            box_brush("wall", [0.0; 3], [64.0; 3], &[]),
            box_brush("floor", [100.0, 0.0, 0.0], [64.0; 3], &[]),
            box_brush("pool", [200.0, 0.0, 0.0], [64.0; 3], &[("is_water", t())]),
        ]);
        let mut g = grid_of(&mut w);
        let (wall, pool, times) = (handle(&w, "wall"), handle(&w, "pool"), g.populations);
        w.set_brush_field(wall, key, value);
        g.sync(&mut w, &Still, &Solve);
        assert_eq!(g.populations, times + 1, "{key}");
        assert!(g.filing_dump() == grid_of(&mut w).filing_dump(), "{key}");
        w.set_brush_field(pool, "is_water", Value::Bool(false));
        g.sync(&mut w, &Still, &Solve);
        assert!(g.filing_dump() == grid_of(&mut w).filing_dump(), "{key}");
        let times = g.populations;
        w.set_brush_field(wall, "note", Value::Int(1));
        g.sync(&mut w, &Still, &Solve);
        assert_eq!(g.populations, times, "{key}: once is enough");
    }
}

/// Scenery given while Play runs is met where it would be had it been there
/// from the start, whether brushes come and go before it or after.
#[test]
fn scenery_added_late_is_filed_as_if_it_had_been_there() {
    use fio_physics::grid::{box_collider, scenery_handle};
    let mut rng = Lcg(7);
    let boxes: Vec<_> = (0..40)
        .map(|i| {
            let at = [rng.uniform(-900.0, 900.0), 20.0, rng.uniform(-900.0, 900.0)];
            let size = [rng.uniform(20.0, 700.0), 40.0, 60.0];
            box_collider(scenery_handle(i), at, size)
        })
        .collect();
    let brushes = || world_of(pillar_grid(5, 5, 400.0, [64.0, 256.0, 64.0]));
    let kept = |w: &mut fio_world::World| {
        let mut g = grid_of(w);
        g.adopt_prep(Default::default());
        g
    };
    let met = |g: &SpatialGrid| -> BTreeSet<_> {
        let of = |rows: &[u32]| rows.iter().map(|&r| g.handle(r).slot).collect::<Vec<_>>();
        g.cells().iter().map(|(c, rows)| (*c, of(rows))).collect()
    };
    let (mut w, mut v) = (brushes(), brushes());
    let (mut late, mut whole) = (kept(&mut w), kept(&mut v));
    whole.set_scenery(boxes.clone(), Vec::new());
    let some = |of: &dyn Fn(usize) -> bool| -> Vec<_> {
        let some = boxes.iter().enumerate().filter(|(i, _)| of(*i));
        some.map(|(_, c)| c.clone()).collect()
    };
    late.set_scenery(some(&|i| i % 4 == 1), Vec::new());
    for (k, rest) in [2, 0, 3].into_iter().enumerate() {
        // Twice: the first may file everything, the next puts it in place.
        for hidden in [true, false, true] {
            for (w, g) in [(&mut w, &mut late), (&mut v, &mut whole)] {
                let h = w.brushes.handle(3 + 7 * k);
                w.set_brush_field(h, "hidden", Value::Bool(hidden));
                g.sync(w, &Still, &Solve);
            }
        }
        late.add_scenery(some(&|i| i % 4 == rest), Vec::new());
    }
    assert!(met(&late) == met(&whole));
    let sight = |g: &SpatialGrid| {
        let mut rng = Lcg(11);
        let mut at = || rng.uniform(-1000.0, 1000.0) as f32;
        let mut end = || Vec3::new(at(), 30.0, at());
        let ends: Vec<_> = (0..300).map(|_| (end(), end())).collect();
        ends.iter()
            .map(|(a, b)| g.has_line_of_sight(*a, *b, true))
            .collect::<Vec<_>>()
    };
    assert!(sight(&late) == sight(&whole));
    // And the next brush that changes has all of it in one order again.
    for (w, g) in [(&mut w, &mut late), (&mut v, &mut whole)] {
        let h = w.brushes.handle(0);
        w.set_brush_field(h, "hidden", Value::Bool(true));
        g.sync(w, &Still, &Solve);
    }
    assert!(late.filing_dump() == whole.filing_dump());
}

/// Movers and doors hidden, shown and written to in Play are put in their
/// places, and the rest of the map is not filed again for them: the grid is
/// what a grid made now is.
#[test]
fn a_door_hidden_shown_or_written_to_is_refiled_alone() {
    let door = |id: &str, x: f64| {
        let keys = [
            ("is_door", t()),
            ("door_direction", Value::Str("up".into())),
        ];
        box_brush(id, [x, 0.0, 0.0], [64.0; 3], &keys)
    };
    let mover = |id: &str, x: f64| box_brush(id, [x, 0.0, 0.0], [64.0; 3], &[("is_mover", t())]);
    let mut w = world_of(vec![
        box_brush("a", [0.0; 3], [900.0, 64.0, 64.0], &[]),
        door("door", 100.0),
        box_brush("b", [600.0, 0.0, 0.0], [64.0; 3], &[]),
        mover("lift", 700.0),
        door("other", 1500.0),
        box_brush("c", [100.0, 0.0, 700.0], [64.0; 3], &[]),
    ]);
    let mut g = grid_of(&mut w);
    g.adopt_prep(fio_physics::grid_prep::BrushPrep::new());
    g.populate(&mut w, &Still, &Solve);
    let all = g.filed_all;
    let hidden = |h: bool| ("hidden", Value::Bool(h));
    let steps: [&[(&str, (&str, Value))]; 9] = [
        &[("door", hidden(true))],
        &[("door", hidden(false))],
        &[("door", ("speed", Value::Float(9.0)))],
        &[
            ("door", hidden(true)),
            ("lift", hidden(true)),
            ("a", hidden(true)),
        ],
        &[("other", hidden(true))],
        &[("a", hidden(false)), ("lift", hidden(false))],
        &[
            ("b", ("is_door", t())),
            ("lift", ("is_mover", Value::Bool(false))),
        ],
        &[("door", hidden(false)), ("other", hidden(false))],
        &[("door", ("pos", Value::vec3([300.0, 0.0, 600.0])))],
    ];
    for (i, step) in steps.iter().enumerate() {
        for (id, (key, value)) in step.iter() {
            w.set_brush_field(handle(&w, id), key, value.clone());
        }
        let times = g.populations;
        g.sync(&mut w, &Still, &Solve);
        assert_eq!(g.populations > times, i != 2, "step {i}");
        let made = grid_of(&mut w);
        for ((what, now), (_, new)) in g.filing_dump().iter().zip(made.filing_dump()) {
            assert_eq!(*now, new, "step {i}: {what}");
        }
    }
    assert_eq!(g.filed_all, all, "never the whole map again");
}

// test_mesh_collision_brushes_are_indexed_by_their_mesh_bounds
#[test]
fn mesh_proxies_are_filed_by_mesh_bounds() {
    let bounds = Value::Array(vec![
        Value::vec3([-700.0, 0.0, -700.0]),
        Value::vec3([700.0, 100.0, 700.0]),
    ]);
    let mut w = world_of(vec![box_brush(
        "model",
        [0.0; 3],
        [1.0; 3],
        &[
            ("_collision_mode", Value::Str("mesh".into())),
            ("_mesh_bounds", bounds),
        ],
    )]);
    let g = grid_of(&mut w);
    assert!(g.cells().len() >= 9);
    assert_eq!(
        g.get_nearby_brushes(600.0, 600.0, 0.0),
        vec![handle(&w, "model")]
    );
}

// test_repopulating_drops_the_previous_membership: here the move goes through
// the world (the one write path) and `sync` refiles it.
#[test]
fn a_moved_brush_is_refiled_through_the_journal() {
    let mut w = world_of(vec![box_brush("mover", [0.0; 3], [64.0; 3], &[])]);
    let mut g = grid_of(&mut w);
    let h = handle(&w, "mover");
    assert!(g.cells()[&(0, 0)].iter().any(|&r| g.handle(r) == h));
    w.set_brush_field(h, "pos", Value::vec3([4000.0, 0.0, 4000.0]));
    g.sync(&mut w, &Still, &Solve);
    assert!(!g
        .cells()
        .get(&(0, 0))
        .is_some_and(|b| b.iter().any(|&r| g.handle(r) == h)));
    let c = (
        (4000.0f64 / CELL_SIZE).floor() as i64,
        (4000.0f64 / CELL_SIZE).floor() as i64,
    );
    assert!(g.cells()[&c].iter().any(|&r| g.handle(r) == h));
}

// A script hiding or disabling a brush is seen at once by the player's
// predicate (Python re-reads the dict every tick; here sync re-derives the
// row from the journal) and does not refile it.
#[test]
fn runtime_flags_refresh_live_bits_without_refiling() {
    let mut w = world_of(vec![box_brush("wall", [0.0; 3], [64.0; 3], &[])]);
    let mut g = grid_of(&mut w);
    let h = handle(&w, "wall");
    let row = g.row_of(h).unwrap();
    assert!(g.collider(row).blocks_player);
    let pops = g.populations;
    w.set_brush_field(h, "disabled", Value::Bool(true));
    g.sync(&mut w, &Still, &Solve);
    assert_eq!(g.populations, pops, "a flag write must not repopulate");
    assert!(!g.collider(g.row_of(h).unwrap()).blocks_player);
    w.set_brush_field(h, "disabled", Value::Bool(false));
    // (One that is water now is another thing: seen by the player at once,
    // and no solid once the tick has ended.)
    w.set_brush_field(h, "is_water", Value::Bool(true));
    g.sync_in_tick(&mut w, &Still, &Solve);
    assert_eq!(g.populations, pops);
    assert!(!g.collider(g.row_of(h).unwrap()).blocks_player);
    g.sync(&mut w, &Still, &Solve);
    assert!(g.row_of(h).is_none() && g.water().len() == 1);
    w.set_brush_field(h, "is_water", Value::Bool(false));
    g.sync(&mut w, &Still, &Solve);
    assert!(g.collider(g.row_of(h).unwrap()).blocks_player);
    let pops = g.populations;
    // A size edit refiles.
    w.set_brush_field(h, "size", Value::vec3([2000.0, 64.0, 64.0]));
    g.sync(&mut w, &Still, &Solve);
    assert!(g.populations > pops);
    assert!(g.cells().len() > 1);
}

// test_clear_removes_solids_and_water_alike
#[test]
fn clear_removes_everything() {
    let mut w = world_of(vec![
        box_brush("a", [0.0; 3], [64.0; 3], &[]),
        box_brush("pool", [500.0, 0.0, 0.0], [64.0; 3], &[("is_water", t())]),
    ]);
    let mut g = grid_of(&mut w);
    g.clear();
    assert!(g.cells().is_empty());
    assert!(g.water().is_empty());
    assert!(g.get_nearby_brushes(0.0, 0.0, 0.0).is_empty());
}

// --- Queries ---------------------------------------------------------------------

// test_potential_colliders_never_miss_a_brush_an_exhaustive_scan_finds
#[test]
fn potential_colliders_never_miss() {
    let brushes = pillar_grid(6, 6, 300.0, [64.0, 256.0, 64.0]);
    let refs: Vec<([f64; 3], [f64; 3], String)> = brushes
        .iter()
        .map(|b| {
            (
                b.get("pos").unwrap().as_vec3().unwrap(),
                b.get("size").unwrap().as_vec3().unwrap(),
                b.get("name").unwrap().as_str().unwrap().to_string(),
            )
        })
        .collect();
    let mut w = world_of(brushes);
    let g = grid_of(&mut w);
    for px in [-800.0f32, -10.0, 0.0, 250.0, 900.0] {
        for pz in [-800.0f32, -10.0, 0.0, 250.0, 900.0] {
            let lo = Vec3::new(px - 32.0, 0.0, pz - 32.0);
            let hi = Vec3::new(px + 32.0, 128.0, pz + 32.0);
            let found = names(&w, &g, &g.get_potential_colliders(lo, hi));
            for (p, s, n) in &refs {
                let (bx0, bx1, bz0, bz1) = (
                    p[0] - s[0] * 0.5,
                    p[0] + s[0] * 0.5,
                    p[2] - s[2] * 0.5,
                    p[2] + s[2] * 0.5,
                );
                if bx1 >= lo.x as f64
                    && bx0 <= hi.x as f64
                    && bz1 >= lo.z as f64
                    && bz0 <= hi.z as f64
                {
                    assert!(found.contains(n), "query at ({px}, {pz}) missed {n}");
                }
            }
        }
    }
}

// test_potential_colliders_deduplicates_across_cells,
// test_the_single_cell_fast_path_agrees_with_the_multi_cell_path
#[test]
fn potential_colliders_dedupe_and_fast_path() {
    let mut w = world_of(vec![box_brush(
        "wide",
        [0.0; 3],
        [2000.0, 64.0, 2000.0],
        &[],
    )]);
    let g = grid_of(&mut w);
    let found = g.get_potential_colliders(
        Vec3::new(-900.0, 0.0, -900.0),
        Vec3::new(900.0, 64.0, 900.0),
    );
    assert_eq!(found.len(), 1);
    let mut w = world_of(pillar_grid(3, 3, 100.0, [64.0, 256.0, 64.0]));
    let g = grid_of(&mut w);
    let a = g.get_potential_colliders(Vec3::new(-50.0, 0.0, -50.0), Vec3::new(50.0, 100.0, 50.0));
    assert_eq!(a.len(), 9);
}

// test_get_nearby_brushes_widens_with_the_radius, ..._of_an_empty_region_is_empty
#[test]
fn nearby_brushes_widen_with_radius() {
    let mut w = world_of(vec![
        box_brush("near", [0.0; 3], [64.0; 3], &[]),
        box_brush("far", [1500.0, 0.0, 0.0], [64.0; 3], &[]),
    ]);
    let g = grid_of(&mut w);
    assert_eq!(
        g.get_nearby_brushes(0.0, 0.0, 0.0),
        vec![handle(&w, "near")]
    );
    let wide: BTreeSet<String> = g
        .get_nearby_brushes(0.0, 0.0, 2000.0)
        .into_iter()
        .map(|h| name_of(&w, h))
        .collect();
    assert_eq!(
        wide,
        BTreeSet::from(["far".to_string(), "near".to_string()])
    );
    assert!(g.get_nearby_brushes(50000.0, 50000.0, 0.0).is_empty());
}

// test_raycast_down_finds_the_highest_surface_below_the_start
#[test]
fn raycast_down_finds_the_highest_surface_below() {
    let mut w = world_of(vec![
        box_brush("floor", [0.0; 3], [512.0, 32.0, 512.0], &[]),
        box_brush("platform", [0.0, 100.0, 0.0], [128.0, 32.0, 128.0], &[]),
    ]);
    let g = grid_of(&mut w);
    assert_eq!(g.raycast_down(0.0, 0.0, 1000.0, 0), Some(116.0));
    assert_eq!(g.raycast_down(0.0, 0.0, 50.0, 0), Some(16.0));
    assert_eq!(g.raycast_down(1000.0, 1000.0, 10000.0, 0), None);
}

// test_overlaps_wall_matches_the_box_it_documents, ..._agrees_across_the_single_and_multi_cell_paths
#[test]
fn overlaps_wall_box_and_paths() {
    let mut w = world_of(vec![box_brush(
        "wall",
        [0.0, 50.0, 0.0],
        [64.0, 100.0, 64.0],
        &[],
    )]);
    let g = grid_of(&mut w);
    assert!(g.overlaps_wall(0.0, 0.0, 0.0, 16.0, 0));
    assert!(!g.overlaps_wall(200.0, 0.0, 0.0, 16.0, 0));
    assert!(!g.overlaps_wall(0.0, 200.0, 0.0, 16.0, 0));
    let mut w = world_of(vec![box_brush(
        "wall",
        [CELL_SIZE, 50.0, 0.0],
        [64.0, 100.0, 64.0],
        &[],
    )]);
    let g = grid_of(&mut w);
    assert!(g.overlaps_wall(CELL_SIZE, 0.0, 0.0, 16.0, 0));
    assert!(g.overlaps_wall(CELL_SIZE + 10.0, 0.0, 0.0, 4.0, 0));
}

// test_aabb_and_physics.py::test_overlaps_wall_matches_reference (+ batch forms
// agree with the scalar ones: test_large_cell_queries.py)
#[test]
fn overlaps_wall_and_raycast_match_brute_force_and_batch() {
    let mut rng = Lcg(42);
    let mut brushes = Vec::new();
    for i in 0..150 {
        let p = [
            rng.uniform(-2000.0, 2000.0),
            rng.uniform(-50.0, 200.0),
            rng.uniform(-2000.0, 2000.0),
        ];
        let s = [
            rng.uniform(8.0, 400.0),
            rng.uniform(8.0, 200.0),
            rng.uniform(8.0, 400.0),
        ];
        brushes.push(box_brush(&format!("b{i}"), p, s, &[]));
    }
    let boxes: Vec<[f64; 6]> = brushes
        .iter()
        .map(|b| {
            let p = b.get("pos").unwrap().as_vec3().unwrap();
            let s = b.get("size").unwrap().as_vec3().unwrap();
            [
                p[0] - s[0] * 0.5,
                p[1] - s[1] * 0.5,
                p[2] - s[2] * 0.5,
                p[0] + s[0] * 0.5,
                p[1] + s[1] * 0.5,
                p[2] + s[2] * 0.5,
            ]
        })
        .collect();
    let mut w = world_of(brushes);
    let g = grid_of(&mut w);
    let (mut xs, mut ys, mut zs) = (vec![], vec![], vec![]);
    for _ in 0..400 {
        let (x, y, z) = (
            rng.uniform(-2200.0, 2200.0),
            rng.uniform(-100.0, 250.0),
            rng.uniform(-2200.0, 2200.0),
        );
        let margin = 16.0;
        let m = [x - margin, y, z - margin, x + margin, y + 128.0, z + margin];
        let brute = boxes.iter().any(|b| {
            m[3] > b[0] && m[0] < b[3] && m[4] > b[1] && m[1] < b[4] && m[5] > b[2] && m[2] < b[5]
        });
        assert_eq!(g.overlaps_wall(x, y, z, margin, 0), brute, "at {x} {y} {z}");
        let mut best: Option<f64> = None;
        for b in &boxes {
            if b[0] <= x
                && x <= b[3]
                && b[2] <= z
                && z <= b[5]
                && b[4] <= 1000.0
                && best.map_or(true, |v| b[4] > v)
            {
                best = Some(b[4]);
            }
        }
        assert_eq!(g.raycast_down(x, z, 1000.0, 0), best);
        xs.push(x);
        ys.push(y);
        zs.push(z);
    }
    let batch = g.overlaps_wall_batch(&xs, &ys, &zs, 16.0, 0);
    let down = g.raycast_down_batch(&xs, &zs, &[1000.0], 0);
    for i in 0..xs.len() {
        assert_eq!(batch[i], g.overlaps_wall(xs[i], ys[i], zs[i], 16.0, 0));
        let s = g.raycast_down(xs[i], zs[i], 1000.0, 0);
        assert_eq!(s.unwrap_or(f64::NAN).to_bits(), down[i].to_bits());
    }
}

// test_large_cell_queries.py::test_nonfinite_batch_coordinates_remain_misses
#[test]
fn nonfinite_batch_coordinates_miss() {
    let mut w = world_of(vec![box_brush("near", [256.0, 0.0, 256.0], [64.0; 3], &[])]);
    let g = grid_of(&mut w);
    let x = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 256.0];
    let z = [256.0; 4];
    let d = g.raycast_down_batch(&x, &z, &[1000.0], 0);
    assert!(d[0].is_nan() && d[1].is_nan() && d[2].is_nan());
    assert_eq!(d[3], 32.0);
    assert_eq!(
        g.overlaps_wall_batch(&x, &[0.0; 4], &z, 16.0, 0),
        vec![false, false, false, true]
    );
}

// test_large_cell_queries.py::test_batch_queries_match_scalar_for_cells_with_colliding_packed_keys
#[test]
fn distant_cells_do_not_alias() {
    let stride = (1i64 << 21) as f64;
    for sign in [-1.0, 1.0] {
        let coords = [(0.0, sign * stride), (sign, 0.0)];
        let centers: Vec<(f64, f64)> = coords
            .iter()
            .map(|(cx, cz)| (cx * 512.0 + 256.0, cz * 512.0 + 256.0))
            .collect();
        let brushes = centers
            .iter()
            .enumerate()
            .map(|(i, (x, z))| {
                box_brush(
                    &format!("{i}"),
                    [*x, i as f64 * 32.0, *z],
                    [64.0, 32.0, 64.0],
                    &[],
                )
            })
            .collect();
        let mut w = world_of(brushes);
        let g = grid_of(&mut w);
        let xs: Vec<f64> = centers.iter().map(|c| c.0).collect();
        let zs: Vec<f64> = centers.iter().map(|c| c.1).collect();
        let expected: Vec<f64> = centers
            .iter()
            .map(|(x, z)| g.raycast_down(*x, *z, 1000.0, 0).unwrap())
            .collect();
        assert_eq!(g.raycast_down_batch(&xs, &zs, &[1000.0], 0), expected);
        assert_eq!(
            g.overlaps_wall_batch(&xs, &[0.0, 0.0], &zs, 16.0, 0),
            vec![true, true]
        );
    }
}

// --- add_static (test_add_static.py) ---------------------------------------------------

fn props(count: usize, seed: u64) -> Vec<fio_json::Map> {
    let mut rng = Lcg(seed);
    (0..count)
        .map(|i| {
            let p = [
                rng.uniform(-1500.0, 1500.0),
                rng.uniform(0.0, 64.0),
                rng.uniform(-1500.0, 1500.0),
            ];
            let s = [
                rng.uniform(8.0, 300.0),
                rng.uniform(8.0, 128.0),
                rng.uniform(8.0, 300.0),
            ];
            box_brush(&format!("prop{i}"), p, s, &[])
        })
        .collect()
}

// test_added_brushes_are_filed_where_a_populate_files_them,
// test_queries_answer_as_after_a_full_populate
#[test]
fn add_static_answers_as_a_full_populate() {
    let mut base = default_room();
    base.push(box_brush(
        "pillar",
        [600.0, 64.0, 600.0],
        [64.0, 128.0, 64.0],
        &[],
    ));
    let ps = props(120, 7);
    let mut all = base.clone();
    all.extend(ps.iter().cloned());
    let mut w = world_of(all);
    let whole = grid_of(&mut w);
    // The same world, the base populated alone (props hidden by authoring
    // would be skipped; instead populate from a base-only world and add the
    // props' handles from the full world).
    let mut base_world = world_of(base.clone());
    let mut added = grid_of(&mut base_world);
    // add_static files handles of `w`: rebuild `added` over `w` with only
    // the base rows by populating a clone of `w` with the props hidden.
    let _ = &mut added;
    let mut hidden = base.clone();
    hidden.extend(ps.iter().cloned().map(|mut p| {
        p.insert("hidden", Value::Bool(true));
        p
    }));
    let mut w2 = world_of(hidden);
    let mut added = grid_of(&mut w2);
    let prop_handles: Vec<_> = (base.len()..w2.brushes.len())
        .map(|r| w2.brushes.handle(r))
        .collect();
    for r in base.len()..w2.brushes.len() {
        let h = w2.brushes.handle(r);
        w2.remove_brush_field(h, "hidden");
    }
    assert!(added.add_static(&w2, &prop_handles[..50], &Solve));
    assert!(added.add_static(&w2, &prop_handles[50..], &Solve));
    let bucket_names = |world: &fio_world::World, g: &SpatialGrid| {
        let mut m: Vec<((i64, i64), Vec<String>)> = g
            .cells()
            .iter()
            .map(|(c, rows)| {
                (*c, {
                    let mut v = names(world, g, rows);
                    v.sort();
                    v
                })
            })
            .collect();
        m.sort();
        m
    };
    assert_eq!(bucket_names(&w2, &added), bucket_names(&w, &whole));
    let mut rng = Lcg(3);
    for _ in 0..200 {
        let (x, z) = (rng.uniform(-1700.0, 1700.0), rng.uniform(-1700.0, 1700.0));
        let lo = Vec3::new(x as f32 - 20.0, 0.0, z as f32 - 20.0);
        let hi = Vec3::new(x as f32 + 20.0, 40.0, z as f32 + 20.0);
        let mut a = names(&w2, &added, &added.get_potential_colliders(lo, hi));
        let mut b = names(&w, &whole, &whole.get_potential_colliders(lo, hi));
        a.sort();
        b.sort();
        assert_eq!(a, b);
        assert_eq!(
            added.raycast_down(x, z, 1000.0, 0),
            whole.raycast_down(x, z, 1000.0, 0)
        );
        assert_eq!(
            added.overlaps_wall(x, 20.0, z, 16.0, 0),
            whole.overlaps_wall(x, 20.0, z, 16.0, 0)
        );
        let s = Vec3::new(x as f32, 32.0, z as f32);
        let e = Vec3::new(
            rng.uniform(-1700.0, 1700.0) as f32,
            32.0,
            rng.uniform(-1700.0, 1700.0) as f32,
        );
        assert_eq!(
            added.has_line_of_sight(s, e, true),
            whole.has_line_of_sight(s, e, true)
        );
    }
}

// test_kinds_only_populate_files_are_refused,
// test_physics_bodies_hidden_and_fog_are_left_out_as_populate_leaves_them,
// test_every_populate_is_counted
#[test]
fn add_static_refuses_and_skips() {
    for kind in ["is_mover", "is_door", "is_trigger", "is_water"] {
        let mut recs = default_room();
        recs.push(box_brush("new", [0.0; 3], [32.0; 3], &[]));
        recs.push(box_brush(
            "odd",
            [64.0, 0.0, 0.0],
            [32.0; 3],
            &[(kind, t())],
        ));
        let mut w = world_of(recs);
        let mut g = SpatialGrid::new();
        g.populate_from(&world_of(default_room()), &Still, &Solve);
        let _ = &mut w;
        let before = g.cells().clone();
        let hs = [handle(&w, "new"), handle(&w, "odd")];
        assert!(!g.add_static(&w, &hs, &Solve), "{kind}");
        assert_eq!(g.cells(), &before);
    }
    let mut recs = default_room();
    recs.push(box_brush(
        "body",
        [0.0; 3],
        [32.0; 3],
        &[("_physics_body", t())],
    ));
    recs.push(box_brush("hidden", [0.0; 3], [32.0; 3], &[("hidden", t())]));
    recs.push(box_brush("fog", [0.0; 3], [32.0; 3], &[("is_fog", t())]));
    let w = world_of(recs);
    let mut g = SpatialGrid::new();
    assert_eq!(g.populations, 0);
    g.populate_from(&w, &Still, &Solve);
    let hs = [handle(&w, "body"), handle(&w, "hidden"), handle(&w, "fog")];
    assert!(g.add_static(&w, &hs, &Solve));
    let filed = filed_names(&w, &g);
    assert!(!filed.contains("body") && !filed.contains("hidden") && !filed.contains("fog"));
    g.populate_from(&w, &Still, &Solve);
    assert_eq!(g.populations, 2);
}

// --- travel (test_travel_extent_cap.py) ----------------------------------------------

fn mover_rec(distance: f64, direction: [f64; 3]) -> fio_json::Map {
    box_brush(
        "lift",
        [0.0, 100.0, 300.0],
        [8.0; 3],
        &[
            ("is_mover", t()),
            ("speed", Value::Float(64.0)),
            ("distance", Value::Float(distance)),
            ("direction", Value::vec3(direction)),
        ],
    )
}

fn cells_holding(g: &SpatialGrid, h: fio_world::Handle) -> BTreeSet<(i64, i64)> {
    g.cells()
        .iter()
        .filter(|(_, rows)| rows.iter().any(|&r| g.handle(r) == h))
        .map(|(c, _)| *c)
        .collect()
}

// test_an_absurd_travel_is_filed_in_a_bounded_number_of_cells
#[test]
fn absurd_travel_is_capped_and_off_range() {
    for (distance, dir) in [
        (1e9, [1.0, 0.0, 0.0]),
        (1e12, [0.0, 0.0, 1.0]),
        (-1e9, [1.0, 0.0, 0.0]),
        (1e9, [1.0, 0.0, 1.0]),
        (1e15, [1.0, 0.0, 1.0]),
        (1e300, [1.0, 0.0, 0.0]),
    ] {
        let mut w = world_of(vec![
            box_brush("floor", [0.0, -8.0, 0.0], [2048.0, 16.0, 2048.0], &[]),
            mover_rec(distance, dir),
        ]);
        let g = grid_of(&mut w);
        let lift = handle(&w, "lift");
        let held = cells_holding(&g, lift);
        assert!(
            (1..=4).contains(&held.len()),
            "distance {distance}: {} cells",
            held.len()
        );
        assert!(g.cells().len() < 100);
        let row = g.row_of(lift).unwrap();
        assert!(g.off_range().contains(&row));
        let (filed, _) = g.mover_filed(row).unwrap();
        assert!(filed[3] - filed[0] < 32.0);
    }
}

// test_a_capped_mover_still_collides_far_along_its_travel,
// test_the_player_s_collider_query_adds_what_is_off_range
#[test]
fn capped_mover_collides_where_it_is_now() {
    let mut w = world_of(vec![
        box_brush("floor", [0.0, -8.0, 0.0], [2048.0, 16.0, 2048.0], &[]),
        mover_rec(1e9, [1.0, 0.0, 0.0]),
    ]);
    let mut movers = RuntimeTable::default();
    let mut g = SpatialGrid::new();
    g.populate(&mut w, &movers, &Solve);
    assert!(g.overlaps_wall(0.0, 90.0, 300.0, 8.0, 0));
    let lift = handle(&w, "lift");
    movers.set(lift, Runtime::moved([5.0e6, 100.0, 300.0]));
    g.sync(&mut w, &movers, &Solve);
    assert!(g.overlaps_wall(5.0e6, 90.0, 300.0, 8.0, 0));
    assert!(!g.overlaps_wall(2.5e6, 90.0, 300.0, 8.0, 0));
    let row = g.row_of(lift).unwrap();
    let floor = g.row_of(handle(&w, "floor")).unwrap();
    let far = g.get_potential_colliders(
        Vec3::new(5000.0, 0.0, 5000.0),
        Vec3::new(5010.0, 10.0, 5010.0),
    );
    assert_eq!(far, vec![row]);
    let home =
        g.get_potential_colliders(Vec3::new(-10.0, 0.0, 290.0), Vec3::new(10.0, 10.0, 310.0));
    assert_eq!(home.iter().filter(|&&r| r == row).count(), 1);
    assert_eq!(home[0], floor);
    let wide = g.get_potential_colliders(
        Vec3::new(-600.0, 0.0, -600.0),
        Vec3::new(600.0, 10.0, 600.0),
    );
    assert_eq!(wide.iter().filter(|&&r| r == row).count(), 1);
}

// test_travels_up_to_a_million_units_are_filed_exactly_as_before
#[test]
fn ordinary_travels_are_filed_for_their_whole_range() {
    for (distance, dir) in [
        (128.0, [0.0, 1.0, 0.0]),
        (128.0, [1.0, 0.0, 0.0]),
        (4096.0, [1.0, 0.0, 1.0]),
        (1e5, [1.0, 0.0, 0.0]),
        (1e6, [0.0, 0.0, 1.0]),
        (-1e6, [1.0, 0.0, 0.0]),
        (5e4, [1.0, 0.0, 1.0]),
    ] {
        let rec = mover_rec(distance, dir);
        let tr = fio_physics::travel::travel_range(&rec, &Solve);
        let mut w = world_of(vec![rec]);
        let g = grid_of(&mut w);
        let lift = handle(&w, "lift");
        let (x0, z0, x1, z1) = fio_world::spatial::cell_range(
            tr.lo[0] - tr.reach[0],
            tr.lo[2] - tr.reach[2],
            tr.hi[0] + tr.reach[0],
            tr.hi[2] + tr.reach[2],
            CELL_SIZE,
        );
        let expected: BTreeSet<(i64, i64)> = (x0..=x1)
            .flat_map(|x| (z0..=z1).map(move |z| (x, z)))
            .collect();
        assert_eq!(cells_holding(&g, lift), expected, "{distance} {dir:?}");
        assert!(!g.off_range().contains(&g.row_of(lift).unwrap()));
    }
    assert!(MAX_TRAVEL_CELLS as f64 >= 4.0 * (1e6 / 512.0));
}

// --- line of sight (test_spatial_grid.py + test_line_of_sight.py) -------------------

fn los(g: &SpatialGrid, a: [f32; 3], b: [f32; 3]) -> bool {
    g.has_line_of_sight(Vec3::from_array(a), Vec3::from_array(b), true)
}

#[test]
fn line_of_sight_basics() {
    // test_line_of_sight_is_clear_across_an_empty_room, test_a_wall_blocks_line_of_sight
    let mut w = world_of(room(2048.0, 32.0, 256.0, 0.0));
    let g = grid_of(&mut w);
    assert!(los(&g, [-800.0, 60.0, 0.0], [800.0, 60.0, 0.0]));
    let mut r = room(2048.0, 32.0, 256.0, 0.0);
    r.push(box_brush(
        "pillar",
        [0.0, 64.0, 0.0],
        [128.0, 256.0, 128.0],
        &[],
    ));
    let mut w = world_of(r);
    let g = grid_of(&mut w);
    assert!(!los(&g, [-800.0, 64.0, 0.0], [800.0, 64.0, 0.0]));
    // test_a_diagonal_ray_sees_a_brush_straddling_a_cell_boundary
    let mut w = world_of(vec![box_brush(
        "blocker",
        [CELL_SIZE, 64.0, CELL_SIZE],
        [96.0, 256.0, 96.0],
        &[],
    )]);
    let g = grid_of(&mut w);
    let c = CELL_SIZE as f32;
    assert!(!los(&g, [0.0, 64.0, 0.0], [2.0 * c, 64.0, 2.0 * c]));
    // test_a_zero_length_ray_is_always_clear
    let mut w = world_of(vec![box_brush("wall", [0.0; 3], [512.0; 3], &[])]);
    let g = grid_of(&mut w);
    assert!(los(&g, [0.0; 3], [0.0; 3]));
    // test_a_brush_beyond_the_far_end_does_not_block
    let mut w = world_of(vec![box_brush(
        "far",
        [900.0, 64.0, 0.0],
        [64.0, 256.0, 64.0],
        &[],
    )]);
    let g = grid_of(&mut w);
    assert!(los(&g, [0.0, 64.0, 0.0], [400.0, 64.0, 0.0]));
    // test_a_ray_that_stops_short_of_the_wall_reaches_neither
    let mut w = world_of(vec![box_brush(
        "wall",
        [500.0, 0.0, 0.0],
        [32.0, 256.0, 256.0],
        &[],
    )]);
    let g = grid_of(&mut w);
    assert!(los(&g, [0.0; 3], [100.0, 0.0, 0.0]));
    assert!(!los(&g, [0.0; 3], [600.0, 0.0, 0.0]));
}

// test_line_of_sight.py::test_a_ray_between_the_float32_and_float64_faces_agrees:
// the scalar walk tests brush_aabb_bounds' float32 box.
#[test]
fn line_of_sight_tests_the_float32_box() {
    let size = 1500.3;
    let mut w = world_of(vec![box_brush("big", [0.0, 40.0, 0.0], [size; 3], &[])]);
    let g = grid_of(&mut w);
    let glm_hi = aabb_of(&[0.0, 40.0, 0.0, size * 0.5, size * 0.5, size * 0.5])[4];
    let f64_hi = 40.0 + size * 0.5;
    assert!(glm_hi > f64_hi);
    let between = (glm_hi + f64_hi) * 0.5;
    // As PyGLM: the y coordinate goes through glm.vec3 (float32).
    let y = between as f32;
    if (y as f64) > f64_hi && (y as f64) < glm_hi {
        assert!(!los(&g, [-4000.0, y, 0.0], [4000.0, y, 0.0]));
    }
    assert!(!los(
        &g,
        [-4000.0, glm_hi as f32 - 0.01, 0.0],
        [4000.0, glm_hi as f32 - 0.01, 0.0]
    ));
}

// test_movers_and_doors_are_walked_not_copied, test_a_moved_mover_is_seen_live_by_both_paths
#[test]
fn movers_are_seen_where_they_are_now() {
    let mut w = world_of(vec![box_brush(
        "lift",
        [0.0; 3],
        [64.0, 256.0, 256.0],
        &[("is_mover", t())],
    )]);
    let mut movers = RuntimeTable::default();
    let mut g = SpatialGrid::new();
    g.populate(&mut w, &movers, &Solve);
    assert!(!los(&g, [-300.0, 0.0, 0.0], [300.0, 0.0, 0.0]));
    movers.set(handle(&w, "lift"), Runtime::moved([0.0, 900.0, 0.0]));
    g.sync(&mut w, &movers, &Solve);
    assert!(los(&g, [-300.0, 0.0, 0.0], [300.0, 0.0, 0.0]));
}

// test_a_mesh_collision_brush_is_filed_and_tested_by_its_mesh
#[test]
fn mesh_proxy_is_tested_by_its_mesh_bounds() {
    let bounds = Value::Array(vec![
        Value::vec3([-700.0, -128.0, -700.0]),
        Value::vec3([700.0, 128.0, 700.0]),
    ]);
    let mut w = world_of(vec![box_brush(
        "mesh_wall",
        [0.0; 3],
        [64.0, 256.0, 64.0],
        &[
            ("_collision_mode", Value::Str("mesh".into())),
            ("_mesh_bounds", bounds),
        ],
    )]);
    let g = grid_of(&mut w);
    assert!(g.cells().len() > 1);
    assert!(!los(&g, [-300.0, 0.0, 0.0], [300.0, 0.0, 0.0]));
    assert!(!los(&g, [-300.0, 0.0, 600.0], [300.0, 0.0, 600.0]));
    assert!(los(&g, [-300.0, 0.0, 800.0], [300.0, 0.0, 800.0]));
}

// Doors: line of sound passes them, sight does not; doors_near finds them.
#[test]
fn line_of_sound_passes_doors_and_doors_near_finds_them() {
    let mut w = world_of(vec![
        box_brush(
            "door",
            [0.0, 0.0, 0.0],
            [16.0, 256.0, 256.0],
            &[("is_door", t())],
        ),
        box_brush(
            "lift",
            [0.0, 0.0, 1000.0],
            [16.0, 256.0, 256.0],
            &[("is_mover", t())],
        ),
    ]);
    let g = grid_of(&mut w);
    assert!(g.has_doors());
    let (a, b) = (Vec3::new(-300.0, 0.0, 0.0), Vec3::new(300.0, 0.0, 0.0));
    assert!(!g.has_line_of_sight(a, b, true));
    assert!(g.has_line_of_sound(a, b));
    let (a, b) = (
        Vec3::new(-300.0, 0.0, 1000.0),
        Vec3::new(300.0, 0.0, 1000.0),
    );
    assert!(!g.has_line_of_sound(a, b), "a mover stops a sound");
    assert_eq!(
        g.doors_near(-10.0, -10.0, 10.0, 10.0),
        vec![handle(&w, "door")]
    );
    let d = g.ray_hit_distances([-300.0, 0.0, 0.0], &[[1.0, 0.0, 0.0]], 1000.0, true);
    assert!((d[0] - 292.0).abs() < 1e-3);
    let d = g.sound_hit_distances([-300.0, 0.0, 0.0], &[[1.0, 0.0, 0.0]], 1000.0);
    assert_eq!(d[0], 1000.0);
}

// ray_hit_distances agrees with has_line_of_sight: d < hit + 0.1 exactly
// when the point at d is visible (the documented contract).
#[test]
fn ray_hit_distances_agree_with_line_of_sight() {
    let mut rng = Lcg(11);
    let mut brushes = Vec::new();
    for i in 0..60 {
        let p = [
            rng.uniform(-1200.0, 1200.0),
            rng.uniform(-200.0, 200.0),
            rng.uniform(-1200.0, 1200.0),
        ];
        let s = [
            rng.uniform(16.0, 320.0),
            rng.uniform(16.0, 320.0),
            rng.uniform(16.0, 320.0),
        ];
        brushes.push(box_brush(&format!("b{i}"), p, s, &[]));
    }
    let mut w = world_of(brushes);
    let g = grid_of(&mut w);
    let origin = [0.0f32, 0.0, 0.0];
    let mut agree = 0;
    for _ in 0..200 {
        let d = fio_physics::grid::unit([
            rng.uniform(-1.0, 1.0),
            rng.uniform(-0.3, 0.3),
            rng.uniform(-1.0, 1.0),
        ]);
        let hit = g.ray_hit_distances([0.0, 0.0, 0.0], &[d], 1500.0, true)[0];
        for dist in [hit - 5.0, hit + 5.0] {
            if !(1.0..1400.0).contains(&dist) {
                continue;
            }
            let e = Vec3::new(
                (d[0] * dist) as f32,
                (d[1] * dist) as f32,
                (d[2] * dist) as f32,
            );
            assert_eq!(
                g.has_line_of_sight(Vec3::from_array(origin), e, true),
                dist < hit + 0.1,
                "dir {d:?} dist {dist} hit {hit}"
            );
            agree += 1;
        }
    }
    assert!(agree > 100);
}

// --- the traversal (test_line_of_sight.py) ---------------------------------------------

fn walk(g: &SpatialGrid, a: [f64; 3], b: [f64; 3]) -> Vec<(i64, i64)> {
    let s = Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32);
    let e = Vec3::new(b[0] as f32, b[1] as f32, b[2] as f32);
    let d = e - s;
    let len = fio_physics::num::glm_length(d);
    let dir = fio_physics::num::vdiv(d, len as f64);
    g.cells_along_ray(
        [s.x as f64, s.y as f64, s.z as f64],
        [dir.x as f64, dir.y as f64, dir.z as f64],
        len as f64,
    )
}

/// The walk as it was before it had an end of its own (d126a890).
fn walk_before(cs: f64, start: [f64; 3], ray_dir: [f64; 3], ray_len: f64) -> Vec<(i64, i64)> {
    let floor_i = |v: f64| v.floor() as i64;
    let (x0, z0) = (start[0], start[2]);
    let (dx, dz) = (ray_dir[0] * ray_len, ray_dir[2] * ray_len);
    let (mut cx, mut cz) = (floor_i(x0 / cs), floor_i(z0 / cs));
    let mut cells = vec![(cx, cz)];
    let mut remaining = (floor_i((x0 + dx) / cs) - cx).abs() + (floor_i((z0 + dz) / cs) - cz).abs();
    let axis = |d: f64, c: i64, o: f64| match d {
        d if d > 0.0 => (1, ((c + 1) as f64 * cs - o) / d, cs / d),
        d if d < 0.0 => (-1, (c as f64 * cs - o) / d, -cs / d),
        _ => (0, f64::INFINITY, f64::INFINITY),
    };
    let ((step_x, mut tx, ax), (step_z, mut tz, az)) = (axis(dx, cx, x0), axis(dz, cz, z0));
    while remaining > 0 {
        if remaining > 1 && (tx - tz).abs() <= 1e-9 {
            cells.extend([(cx + step_x, cz), (cx, cz + step_z)]);
            (cx, cz, tx, tz, remaining) =
                (cx + step_x, cz + step_z, tx + ax, tz + az, remaining - 2);
        } else if tx < tz {
            (cx, tx, remaining) = (cx + step_x, tx + ax, remaining - 1);
        } else {
            (cz, tz, remaining) = (cz + step_z, tz + az, remaining - 1);
        }
        cells.push((cx, cz));
    }
    cells
}

/// Rays from anywhere to anywhere in a world, and ten times as far.
#[test]
fn a_ray_in_a_world_walks_the_cells_it_always_did() {
    let g = SpatialGrid::new();
    let mut n = 0x9e37_79b9_7f4a_7c15_u64;
    let mut any = |most: f64| {
        n ^= n << 13;
        n ^= n >> 7;
        n ^= n << 17;
        (n as f64 / u64::MAX as f64 * 2.0 - 1.0) * most
    };
    for i in 0..3000 {
        let most = [600.0, 5000.0, 200_000.0, 1e7][if i % 100 == 0 { 3 } else { i % 3 }];
        let mut a = [any(most), any(most), any(most)];
        if i % 5 == 0 {
            a = a.map(|v| (v / 512.0).round() * 512.0);
        }
        let d = match i % 7 {
            0 => [1.0, 0.0, 0.0],
            1 => [0.0, 0.0, -1.0],
            2 => [
                std::f64::consts::FRAC_1_SQRT_2,
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
            ],
            _ => [any(1.0), any(1.0), any(1.0)],
        };
        let len = any(most * 10.0).abs();
        assert!(
            g.cells_along_ray(a, d, len) == walk_before(g.cell_size, a, d, len),
            "{a:?} {d:?} {len}"
        );
    }
}

/// From, towards and at places no world has: it ends, and soon.
#[test]
fn a_ray_out_of_any_world_ends() {
    let g = SpatialGrid::new();
    let odd = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e300,
        -1e300,
        9e18,
        -9.3e18,
        1e10,
        0.0,
    ];
    let mut longest = 0;
    for a in odd {
        for b in odd {
            for len in [f64::NAN, f64::INFINITY, 1e300, 1.0] {
                longest = longest.max(g.cells_along_ray([a, 0.0, b], [b, 0.0, a], len).len());
                longest = longest.max(g.cells_along_ray([a, a, a], [0.5, 0.0, 0.5], len).len());
            }
        }
        let far = Vec3::new(a as f32, 0.0, a as f32);
        g.has_line_of_sight(Vec3::ZERO, far, true);
        g.has_line_of_sight(far, Vec3::ZERO, true);
        g.nearby_rows(a, a, 1e300);
        g.get_potential_colliders(Vec3::new(-1e30, 0.0, -1e30), Vec3::new(1e30, 0.0, 1e30));
        g.overlaps_wall(a, a, a, 1e300, 0);
        g.doors_near(-1e300, -1e300, 1e300, 1e300);
    }
    assert!(longest <= 2 * fio_world::spatial::MOST_CELLS, "{longest}");
}

/// `cargo test --release ... -- --ignored --nocapture the_time_a_walk_takes`
#[test]
#[ignore = "a measurement"]
fn the_time_a_walk_takes() {
    let g = SpatialGrid::new();
    let rays: Vec<_> = (0..4000)
        .map(|i| (f64::from(i) * 0.37, f64::from(i % 13) * 300.0 + 40.0))
        .map(|(a, len)| ([a * 10.0, 0.0, -a * 7.0], [a.cos(), 0.0, a.sin()], len))
        .collect();
    for _ in 0..3 {
        for (what, old) in [("before", true), ("now", false)] {
            let (t, mut n) = (std::time::Instant::now(), 0);
            for _ in 0..200 {
                for &(a, d, len) in &rays {
                    n += if old {
                        walk_before(g.cell_size, a, d, len)
                    } else {
                        g.cells_along_ray(a, d, len)
                    }
                    .len();
                }
            }
            println!(
                "{what}: {:.1} ns a ray ({n} cells)",
                t.elapsed().as_nanos() as f64 / (200 * rays.len()) as f64
            );
        }
    }
}

#[test]
fn traversal_shape() {
    let g = SpatialGrid::new();
    // test_a_ray_inside_one_cell_visits_only_that_cell, test_a_vertical_ray_visits_only_the_column_it_is_in
    assert_eq!(
        walk(&g, [100.0, 0.0, 100.0], [300.0, 0.0, 200.0]),
        vec![(0, 0)]
    );
    assert_eq!(
        walk(&g, [100.0, -500.0, 100.0], [100.0, 500.0, 100.0]),
        vec![(0, 0)]
    );
    // test_the_traversal_closes_the_sampling_gap
    assert!(walk(&g, [10.0, 0.0, 10.0], [3726.0, 0.0, 3355.0]).contains(&(1, 0)));
    // test_a_ray_that_starts_exactly_on_a_cell_boundary
    assert_eq!(
        walk(&g, [512.0, 0.0, 100.0], [900.0, 0.0, 100.0])[0],
        (1, 0)
    );
    // test_a_ray_through_an_exact_grid_corner
    let cells: BTreeSet<_> = walk(&g, [12.0, 0.0, 12.0], [1012.0, 0.0, 1012.0])
        .into_iter()
        .collect();
    for c in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        assert!(cells.contains(&c));
    }
    // test_every_direction_walks_the_same_cells_either_way
    for (a, b) in [
        ([-1300.0, 0.0, 100.0], [1300.0, 0.0, 100.0]),
        ([100.0, 0.0, -1300.0], [100.0, 0.0, 1300.0]),
        ([-1300.0, 0.0, -1300.0], [1300.0, 0.0, 1300.0]),
        ([-1300.0, 0.0, 1300.0], [1300.0, 0.0, -1300.0]),
    ] {
        let f: BTreeSet<_> = walk(&g, a, b).into_iter().collect();
        let r: BTreeSet<_> = walk(&g, b, a).into_iter().collect();
        assert_eq!(f, r);
    }
}

// test_the_walk_is_contiguous_and_ends_where_the_ray_does,
// test_the_walk_never_misses_a_cell_the_ray_is_inside
#[test]
fn traversal_is_contiguous_and_complete() {
    let g = SpatialGrid::new();
    let mut rng = Lcg(5);
    for _ in 0..200 {
        let a = [
            rng.uniform(-3000.0, 3000.0),
            rng.uniform(-3000.0, 3000.0),
            rng.uniform(-3000.0, 3000.0),
        ];
        let b = [
            rng.uniform(-3000.0, 3000.0),
            rng.uniform(-3000.0, 3000.0),
            rng.uniform(-3000.0, 3000.0),
        ];
        let cells = walk(&g, a, b);
        let fa = |v: f64| (v as f32 as f64 / CELL_SIZE).floor() as i64;
        assert_eq!(cells[0], (fa(a[0]), fa(a[2])));
        assert_eq!(*cells.last().unwrap(), (fa(b[0]), fa(b[2])));
        for pair in cells.windows(2) {
            assert_eq!(
                (pair[0].0 - pair[1].0).abs() + (pair[0].1 - pair[1].1).abs(),
                1
            );
        }
        let set: BTreeSet<_> = cells.iter().copied().collect();
        for i in 0..=400 {
            let t = i as f64 / 400.0;
            let (x, z) = (a[0] + (b[0] - a[0]) * t, a[2] + (b[2] - a[2]) * t);
            // Stay clear of the boundaries themselves (float32 inputs).
            if (x / CELL_SIZE).fract().abs() < 1e-6 || (z / CELL_SIZE).fract().abs() < 1e-6 {
                continue;
            }
            let c = (
                (x / CELL_SIZE).floor() as i64,
                (z / CELL_SIZE).floor() as i64,
            );
            let near_edge = |v: f64| {
                let f = (v / CELL_SIZE).rem_euclid(1.0);
                !(1e-4..=1.0 - 1e-4).contains(&f)
            };
            if near_edge(x) || near_edge(z) {
                continue;
            }
            assert!(set.contains(&c), "{a:?} -> {b:?} passes {c:?}");
        }
    }
}

// --- columns (test_slopes_and_terrain.py) ------------------------------------------------

fn ramp(rise: f64) -> fio_json::Map {
    let top = 400.0 * rise;
    let n = [-rise, 1.0, 0.0];
    let len = (rise * rise + 1.0).sqrt();
    let offset = (n[0] * -200.0) / len;
    angled_brush(
        "ramp",
        [0.0, top / 2.0, 0.0],
        [400.0, top, 400.0],
        n,
        Some(offset),
    )
}

// test_the_grid_gives_an_angled_brushs_true_surface_not_its_box,
// test_a_boxs_column_is_its_box
#[test]
fn columns_give_the_true_surface() {
    let mut w = world_of(vec![
        box_brush("floor", [0.0, -50.0, 0.0], [4000.0, 100.0, 4000.0], &[]),
        ramp(0.5),
    ]);
    let g = grid_of(&mut w);
    let r = g.row_of(handle(&w, "ramp")).unwrap();
    for (x, want) in [(-150.0, 25.0), (0.0, 100.0), (150.0, 175.0)] {
        let (b, t) = g.column(r, x, 0.0);
        assert!((t - want).abs() < 1e-9, "{x}: {t}");
        assert!(b.abs() < 1e-9);
    }
    assert!((g.row_bounds(r)[4] - 200.0).abs() < 1e-9);
    let (b, t) = g.column(r, 250.0, 0.0);
    assert!(b.is_nan() && t.is_nan());
    let f = g.row_of(handle(&w, "floor")).unwrap();
    assert_eq!(g.column(f, 0.0, 0.0), (-100.0, 0.0));
    assert_eq!(g.column(f, 1999.0, 0.0), (-100.0, 0.0));
    assert!(g.column(f, 2001.0, 0.0).1.is_nan());
}

// test_a_turned_brushs_column_follows_it
#[test]
fn a_turned_movers_column_follows_it() {
    let mut w = world_of(vec![
        box_brush("floor", [0.0, -50.0, 0.0], [4000.0, 100.0, 4000.0], &[]),
        box_brush(
            "slab",
            [0.0, 200.0, 0.0],
            [200.0, 20.0, 200.0],
            &[("is_mover", t())],
        ),
    ]);
    let mut movers = RuntimeTable::default();
    let mut g = SpatialGrid::new();
    g.populate(&mut w, &movers, &Solve);
    let r = g.row_of(handle(&w, "slab")).unwrap();
    for x in [-50.0, 0.0, 50.0] {
        assert_eq!(g.column(r, x, 0.0).1, 210.0);
    }
    movers.set(
        handle(&w, "slab"),
        Runtime::spun([0.0, 200.0, 0.0], [0.0, 0.0, 1.0], 45.0),
    );
    g.sync(&mut w, &movers, &Solve);
    let (a, b) = (g.column(r, -50.0, 0.0).1, g.column(r, 50.0, 0.0).1);
    assert!((b - a - 100.0).abs() < 1e-6, "{a} {b}");
}

// test_a_world_without_terrain_has_no_terrain_heights
#[test]
fn terrain_heights_only_when_solid() {
    let mut g = SpatialGrid::new();
    assert!(g.terrain().is_none());
    assert!(g.terrain_heights(&[0.0], &[0.0]).is_none());
    g.set_terrain(Some(Arc::new(FlatTerrain {
        height: 5.0,
        solid: false,
    })));
    assert!(g.terrain_heights(&[0.0], &[0.0]).is_none());
    g.set_terrain(Some(Arc::new(FlatTerrain {
        height: 5.0,
        solid: true,
    })));
    assert_eq!(g.terrain_heights(&[0.0], &[0.0]), Some(vec![5.0]));
}

// Gravity volumes are filed apart by footprint, never solid.
#[test]
fn gravity_volumes_are_filed_apart() {
    let mut w = world_of(vec![box_brush(
        "vol",
        [0.0, 100.0, 0.0],
        [1200.0, 200.0, 200.0],
        &[("is_gravity_volume", t())],
    )]);
    let g = grid_of(&mut w);
    assert!(g.cells().is_empty());
    assert_eq!(g.gravity_volumes_at(700.0, 0.0), vec![handle(&w, "vol")]);
    assert!(g.gravity_volumes_at(5000.0, 0.0).is_empty());
    // x -600..600 spans cells -2..1, z -100..100 spans -1..0.
    assert_eq!(g.gravity_volume_cells().len(), 8);
}

// box_pairs: each box with every row filed in a cell its footprint touches
// (the broad phase Soma reads); a row sharing two cells with a box comes twice.
#[test]
fn box_pairs_cover_every_touched_cell() {
    let mut w = world_of(vec![
        box_brush("wide", [0.0; 3], [2000.0, 64.0, 64.0], &[]),
        box_brush("small", [100.0, 0.0, 100.0], [16.0; 3], &[]),
    ]);
    let g = grid_of(&mut w);
    let (q, r) = g.box_pairs(
        &[[-10.0, 0.0, -10.0], [300.0, 0.0, 0.0]],
        &[[10.0, 10.0, 10.0], [700.0, 10.0, 10.0]],
        0,
    );
    let wide = g.row_of(handle(&w, "wide")).unwrap();
    let small = g.row_of(handle(&w, "small")).unwrap();
    let firsts: Vec<(u32, u32)> = q.iter().copied().zip(r.iter().copied()).collect();
    assert!(firsts.contains(&(0, wide)) && firsts.contains(&(0, small)));
    assert_eq!(
        firsts.iter().filter(|p| **p == (1, wide)).count(),
        2,
        "cells 1 and 2 both hold it"
    );
    // A box too wide to walk takes the spanning path and finds the same.
    let (q2, r2) = g.box_pairs(&[[-5000.0, 0.0, -10.0]], &[[5000.0, 10.0, 10.0]], 0);
    assert!(q2.iter().all(|&x| x == 0));
    assert!(r2.contains(&wide) && r2.contains(&small));
}

/// `box_pairs` as Python has it (whole lists, masked at the end): what the
/// visitor must hand over, pair for pair and in this order.
fn pairs_listed(g: &SpatialGrid, lo: &[[f64; 3]], hi: &[[f64; 3]], passes: u32) -> Vec<(u32, u32)> {
    let cs = g.cell_size;
    let mut out = Vec::new();
    let filed = |cx: f64, cz: f64| match cx.is_finite() && cz.is_finite() {
        true => g
            .cells()
            .get(&(cx as i64, cz as i64))
            .cloned()
            .unwrap_or_default(),
        false => Vec::new(),
    };
    let n = lo.len();
    let own: Vec<[f64; 2]> = lo
        .iter()
        .map(|l| [(l[0] / cs).floor(), (l[2] / cs).floor()])
        .collect();
    let mut more: Vec<[f64; 2]> = (0..n)
        .map(|q| {
            [
                (hi[q][0] / cs).floor() - own[q][0],
                (hi[q][2] / cs).floor() - own[q][1],
            ]
        })
        .collect();
    for q in 0..n {
        out.extend(
            filed(own[q][0], own[q][1])
                .into_iter()
                .map(|r| (q as u32, r)),
        );
    }
    if !g.cells().is_empty() {
        for q in 0..n {
            out.extend(g.off_range().iter().map(|&r| (q as u32, r)));
        }
    }
    let mut coords: Vec<_> = g.cells().keys().copied().collect();
    coords.sort_unstable();
    for q in 0..n {
        let side = more[q][0].max(more[q][1]) + 1.0;
        if side * side <= MAX_WALK_CELLS && side.is_finite() {
            continue;
        }
        let ([x0, z0], [mx, mz]) = (own[q], more[q]);
        for &(cx, cz) in &coords {
            let (fx, fz) = (cx as f64, cz as f64);
            if fx >= x0 && fx <= x0 + mx && fz >= z0 && fz <= z0 + mz && !(fx == x0 && fz == z0) {
                out.extend(filed(fx, fz).into_iter().map(|r| (q as u32, r)));
            }
        }
        more[q] = [0.0; 2];
    }
    let span = |a: usize| more.iter().fold(0.0f64, |m, v| m.max(v[a])) as i64;
    for dx in 0..=span(0) {
        for dz in 0..=span(1) {
            for q in 0..n {
                let (fx, fz) = (dx as f64, dz as f64);
                if (dx, dz) != (0, 0) && more[q][0] >= fx && more[q][1] >= fz {
                    out.extend(
                        filed(own[q][0] + fx, own[q][1] + fz)
                            .into_iter()
                            .map(|r| (q as u32, r)),
                    );
                }
            }
        }
    }
    out.retain(|&(_, r)| passes == 0 || g.row_passes(r) & passes == 0);
    out
}

#[test]
fn the_broad_phase_hands_over_pythons_pairs_in_pythons_order() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move |span: f64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * span
    };
    let mut brushes = Vec::new();
    for i in 0..300 {
        let size = [random(900.0).abs() + 1.0, 64.0, random(300.0).abs() + 1.0];
        // Every fifth a clip brush that stops the player alone.
        let faces = fio_geometry::faces::FACE_TAGS.map(|f| (f, Value::from("tools/clip.png")));
        let clip = [
            ("textures", Value::Object(faces.into_iter().collect())),
            ("clip_filters", "player".into()),
        ];
        let extra = if i % 5 == 0 { &clip[..] } else { &[] };
        brushes.push(box_brush(
            &format!("b{i}"),
            [random(6000.0), random(200.0), random(6000.0)],
            size,
            extra,
        ));
    }
    let mut w = world_of(brushes);
    let g = grid_of(&mut w);
    let (mut lo, mut hi) = (Vec::new(), Vec::new());
    for i in 0..400 {
        let at = [random(7000.0), random(200.0), random(7000.0)];
        let reach = match i % 20 {
            0 => 700.0,
            1 => 20_000.0,
            4 => 2500.0,
            2 => f64::NAN,
            3 => f64::INFINITY,
            _ => random(120.0).abs(),
        };
        lo.push(at.map(|v| v - reach));
        hi.push(at.map(|v| v + reach));
    }
    let masks = [0, 1, 2, 4, 8, 16];
    for mask in masks {
        let mut got = Vec::new();
        g.visit_box_pairs(&lo, &hi, mask, |q, r| got.push((q, r)));
        assert!(got == pairs_listed(&g, &lo, &hi, mask), "mask {mask}");
        assert!(got.len() > 1000);
    }
    assert!(
        masks
            .iter()
            .any(|&m| g.box_pairs(&lo, &hi, m).0.len() != g.box_pairs(&lo, &hi, 0).0.len()),
        "a mask left some out"
    );
    // Where a row is filed first is where a search for it finds it.
    for r in 0..g.len() as u32 {
        let first = g
            .cells()
            .iter()
            .filter_map(|(&(x, z), rows)| Some((x, z, rows.iter().position(|&o| o == r)?)))
            .min();
        assert_eq!(Some(g.cell_order(r)), first);
    }
}
