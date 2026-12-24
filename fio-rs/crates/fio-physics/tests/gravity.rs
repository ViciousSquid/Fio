//! Gravity volumes and the player's gravity frame.
//!
//! Ported from tests/engine/test_gravity_volume_runtime.py,
//! tests/engine/test_gravity_affects.py and tests/engine/test_gravity_player.py
//! (each test names its source), plus the lookup side of
//! tests/physics/test_gravity_volume_review.py (a body's kept answer).

mod common;

use common::*;
use fio_geometry::gravity::DIRECTIONS;
use fio_geometry::Solve;
use fio_json::{Map, Value};
use fio_physics::gravity_frame::{
    self, angles_of, carry_view_through, frame_for, step_player, view_basis, view_vectors,
    ROLL_TIME,
};
use fio_physics::gravity_volumes::*;
use fio_physics::player::Ground;
use fio_physics::{Extras, MoveInput, Player, Scene, SpatialGrid, Still};
use fio_world::World;

const DT: f64 = 1.0 / 60.0;

fn dir(name: &str) -> [f64; 3] {
    DIRECTIONS.iter().find(|(n, _)| *n == name).unwrap().1
}

fn s(v: &str) -> Value {
    Value::Str(v.into())
}

fn vol_brush(name: &str, pos: [f64; 3], size: [f64; 3], extra: &[(&str, Value)]) -> Map {
    let mut props = vec![("is_gravity_volume", Value::Bool(true))];
    props.extend(extra.iter().cloned());
    box_brush(name, pos, size, &props)
}

/// `_field(*brushes)`: a grid populated from the brushes, volumes synced.
fn field(brushes: Vec<Map>) -> (World, SpatialGrid, GravityVolumes) {
    let mut w = world_of(brushes);
    let g = grid_of(&mut w);
    let mut f = GravityVolumes::new();
    f.sync(&g, &w, &Solve);
    (w, g, f)
}

fn lone_volume(extra: &[(&str, Value)]) -> Volume {
    let (w, _g, f) = field(vec![vol_brush(
        "V",
        [0.0, 400.0, 0.0],
        [800.0, 800.0, 800.0],
        extra,
    )]);
    let _ = w;
    f.volumes[0].clone()
}

// -- test_gravity_volume_runtime.py ------------------------------------------------

#[test]
fn sending_the_same_direction_again_does_not_restart_the_blend() {
    let mut v = lone_volume(&[("gravity_blend_time", Value::Float(0.5))]);
    let up = dir("up");
    assert!(v.set_direction(up));
    for _ in 0..10 {
        v.advance(0.1);
        assert!(!v.set_direction(up));
    }
    assert_eq!(v.down, up);
    assert!(!v.blending());
    assert!((v.scale - v.strength).abs() < 1e-12);
}

#[test]
fn a_repeat_during_the_fade_in_is_ignored_too() {
    let mut v = lone_volume(&[("gravity_blend_time", Value::Float(0.5))]);
    let up = dir("up");
    v.set_direction(up);
    v.advance(0.3);
    assert_eq!(v.phase(), Some(Phase::In));
    assert_eq!(v.down, up);
    let scale = v.scale;
    assert!(!v.set_direction(up));
    assert_eq!(v.phase(), Some(Phase::In));
    assert_eq!(v.scale, scale);
}

#[test]
fn a_different_direction_still_reverses_the_fade() {
    let mut v = lone_volume(&[("gravity_blend_time", Value::Float(0.5))]);
    v.set_direction(dir("up"));
    v.advance(0.1);
    assert!(v.set_direction(dir("down")));
    assert_eq!(v.phase(), Some(Phase::In));
    assert!(v.set_direction(dir("east")));
    assert_eq!(v.phase(), Some(Phase::Out));
}

#[test]
fn the_same_direction_during_a_strength_ramp_changes_nothing() {
    let mut v = lone_volume(&[("gravity_blend_time", Value::Float(0.5))]);
    v.set_strength(&Value::Float(2.0));
    assert_eq!(v.phase(), Some(Phase::Ramp));
    assert!(!v.set_direction(dir("down")));
    assert_eq!(v.phase(), Some(Phase::Ramp));
}

#[test]
fn a_repopulate_after_the_brush_moved_takes_its_new_bounds_and_keeps_live_state() {
    let (mut w, mut g, mut f) = field(vec![vol_brush(
        "V",
        [0.0, 400.0, 0.0],
        [200.0, 200.0, 200.0],
        &[("gravity_blend_time", Value::Float(0.0))],
    )]);
    let h = handle(&w, "V");
    assert!(matches!(
        f.handle_input(h, "SetStrength", "0.5", None),
        InputOutcome::Taken { .. }
    ));
    w.brush_record_mut(h)
        .unwrap()
        .insert("pos", Value::vec3([1000.0, 400.0, 0.0]));
    g.populate(&mut w, &Still, &Solve);
    f.update(DT, &g, &w, &Solve);
    let v = f.volume_of(h).unwrap();
    assert_eq!((v.strength, v.scale), (0.5, 0.5), "the same live volume");
    assert_eq!(
        (v.lo, v.hi),
        ([900.0, 300.0, -100.0], [1100.0, 500.0, 100.0])
    );
    assert_eq!(
        f.volume_at(&g, 1000.0, 400.0, 0.0, AFFECTS_ALL)
            .map(|v| v.brush),
        Some(h)
    );
    assert!(f.volume_at(&g, 0.0, 400.0, 0.0, AFFECTS_ALL).is_none());
}

#[test]
fn an_outside_answer_does_not_hold_on_a_volumes_face() {
    let (_w, g, f) = field(vec![vol_brush(
        "V",
        [15.0, 100.0, 100.0],
        [10.0, 200.0, 200.0],
        &[("gravity_direction", s("up"))],
    )]);
    let (v, _lo, hi) = f.lookup_box(&g, 0.0, 100.0, 100.0, AFFECTS_ALL);
    assert!(v.is_none());
    assert!(hi[0] < 10.0, "the face is the volume's");
    assert!(f.volume_at(&g, 10.0, 100.0, 100.0, AFFECTS_ALL).is_some());
    let mut t = Tracked::new(0);
    let (st, _, _) = f.tracked_gravity(&g, &mut t, 0.0, 100.0, 100.0, DT, AFFECTS_ALL);
    assert!(st.volume.is_none());
    let (st, _, _) = f.tracked_gravity(&g, &mut t, 10.0, 100.0, 100.0, DT, AFFECTS_ALL);
    assert_eq!(st.volume, Some(f.volumes[0].brush));
    let mut out = GravityBoxes::default();
    f.gravity_boxes(&g, &[[0.0, 100.0, 100.0]], AFFECTS_ALL, &mut out);
    assert!(out.hi[0][0] < 10.0);
}

#[test]
fn no_point_of_an_outside_box_is_inside_the_volume() {
    let (_w, g, f) = field(vec![vol_brush(
        "V",
        [15.0, 100.0, 100.0],
        [10.0, 200.0, 200.0],
        &[],
    )]);
    for x in [0.0, 3.0, 9.0, 9.999999, -1e6 + 0.5] {
        let (v, lo, hi) = f.lookup_box(&g, x, 100.0, 100.0, AFFECTS_ALL);
        if v.is_none() && lo[0] <= hi[0] {
            assert!(!f.volumes[0].contains(hi[0], 100.0, 100.0), "x = {x}");
        }
    }
}

#[test]
fn an_answer_does_not_hold_on_the_next_cells_edge() {
    let (_w, g, f) = field(vec![vol_brush(
        "V",
        [612.0, 100.0, 100.0],
        [200.0, 200.0, 200.0],
        &[],
    )]);
    let (v, _lo, hi) = f.lookup_box(&g, 500.0, 100.0, 100.0, AFFECTS_ALL);
    assert!(v.is_none());
    assert!(hi[0] < 512.0);
    assert!(f.volume_at(&g, 512.0, 100.0, 100.0, AFFECTS_ALL).is_some());
}

#[test]
fn inside_answers_still_hold_on_the_volumes_own_faces() {
    let (_w, g, f) = field(vec![vol_brush(
        "V",
        [0.0, 400.0, 0.0],
        [400.0, 400.0, 400.0],
        &[],
    )]);
    let (v, lo, hi) = f.lookup_box(&g, 0.0, 400.0, 0.0, AFFECTS_ALL);
    assert_eq!(v, Some(0));
    assert_eq!((lo[1], hi[1]), (200.0, 600.0));
}

#[test]
fn batched_boxes_are_the_point_lookups_around_nested_volumes() {
    // (`test_both_paths_give_the_same_boxes_around_nested_volumes`: Rust
    // has the one path; the batch must be the point lookups.)
    let (_w, g, f) = field(vec![
        vol_brush("Outer", [0.0, 400.0, 0.0], [800.0, 800.0, 800.0], &[]),
        vol_brush(
            "Inner",
            [100.0, 300.0, 50.0],
            [100.0, 100.0, 100.0],
            &[("gravity_direction", s("east"))],
        ),
    ]);
    let mut pts = vec![[50.0, 300.0, 50.0], [-400.0, 400.0, 0.0]];
    let mut seed = 3u64;
    let mut rnd = |lo: f64, hi: f64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        lo + (hi - lo) * ((seed >> 11) as f64 / (1u64 << 53) as f64)
    };
    for _ in 0..38 {
        pts.push([rnd(-500.0, 500.0), rnd(-100.0, 900.0), rnd(-500.0, 500.0)]);
    }
    let mut out = GravityBoxes::default();
    f.gravity_boxes(&g, &pts, AFFECTS_ALL, &mut out);
    let inner = f.volumes.iter().position(|v| v.name == "Inner").unwrap();
    let mut saw_inner = false;
    for (i, p) in pts.iter().enumerate() {
        let (v, lo, hi) = f.lookup_box(&g, p[0], p[1], p[2], AFFECTS_ALL);
        assert_eq!((out.inside[i], out.lo[i], out.hi[i]), (v.is_some(), lo, hi));
        if let Some(k) = v {
            assert_eq!(out.down[i], f.volumes[k].down);
            saw_inner |= k == inner;
        }
    }
    assert!(saw_inner, "the inner volume wins where it holds the point");
    assert_eq!(
        f.lookup_box(&g, 50.0, 300.0, 50.0, AFFECTS_ALL).0,
        Some(inner)
    );
}

#[test]
fn a_vast_gravity_volume_is_left_out_not_filed_under_every_cell() {
    let side = 512.0 * (((fio_physics::grid::MAX_STATIC_CELLS as f64).sqrt() as i64 + 2) as f64);
    let (w, g, f) = field(vec![
        vol_brush("Vast", [0.0, 0.0, 0.0], [side, 100.0, side], &[]),
        vol_brush("Normal", [0.0, 400.0, 0.0], [1200.0, 800.0, 1200.0], &[]),
    ]);
    assert_eq!(g.gravity_volumes(), &[handle(&w, "Normal")]);
    assert_eq!(g.gravity_volume_cells().len(), 16);
    assert_eq!(f.volumes.len(), 1);
}

#[test]
fn each_player_has_its_own_grace() {
    let (_w, g, mut f) = field(vec![vol_brush(
        "V",
        [0.0, 400.0, 0.0],
        [800.0, 800.0, 800.0],
        &[("gravity_direction", s("east"))],
    )]);
    let me = f.volumes[0].brush;
    let (inside, outside) = ([0.0, 400.0, 0.0], [2000.0, 400.0, 0.0]);
    assert_eq!(f.player_gravity(1, &g, inside, DT).0.volume, Some(me));
    assert_eq!(
        f.player_gravity(1, &g, outside, DT).0.volume,
        Some(me),
        "grace"
    );
    assert_eq!(
        f.player_gravity(2, &g, outside, DT).0.volume,
        None,
        "no grace from the other's"
    );
    assert_eq!(
        f.player_gravity(1, &g, outside, DT).0.volume,
        Some(me),
        "which goes on"
    );
}

// -- test_gravity_affects.py -----------------------------------------------------------

#[test]
fn a_volume_pulls_everything_by_default() {
    assert_eq!(lone_volume(&[]).affects, AFFECTS_ALL);
}

#[test]
fn physics_only_reads_from_the_flags_and_saved_strings() {
    let v = lone_volume(&[
        ("gravity_affects_player", Value::Bool(false)),
        ("gravity_affects_monsters", s("false")),
    ]);
    assert_eq!(v.affects, AFFECTS_PHYSICS);
}

#[test]
fn a_physics_only_volume_is_not_there_for_the_player() {
    let (_w, g, mut f) = field(vec![vol_brush(
        "V",
        [0.0, 400.0, 0.0],
        [800.0, 800.0, 800.0],
        &[
            ("gravity_direction", s("up")),
            ("gravity_affects_player", Value::Bool(false)),
            ("gravity_affects_monsters", Value::Bool(false)),
        ],
    )]);
    assert_eq!(f.affects, AFFECTS_PHYSICS);
    assert!(f.volume_at(&g, 0.0, 400.0, 0.0, AFFECTS_PLAYER).is_none());
    assert!(f.volume_at(&g, 0.0, 400.0, 0.0, AFFECTS_MONSTERS).is_none());
    assert!(f.volume_at(&g, 0.0, 400.0, 0.0, AFFECTS_PHYSICS).is_some());
    assert_eq!(
        f.gravity_at(&g, 0.0, 400.0, 0.0, AFFECTS_PLAYER),
        GravityState::WORLD
    );
    assert_eq!(
        f.player_gravity(1, &g, [0.0, 400.0, 0.0], DT).0,
        GravityState::WORLD
    );
}

#[test]
fn a_volume_not_for_the_asker_does_not_cut_its_box() {
    let (_w, g, f) = field(vec![vol_brush(
        "Phys",
        [0.0, 400.0, 0.0],
        [200.0, 200.0, 200.0],
        &[
            ("gravity_direction", s("up")),
            ("gravity_affects_player", Value::Bool(false)),
        ],
    )]);
    let (_, _, hi) = f.lookup_box(&g, 0.0, 100.0, 0.0, AFFECTS_PLAYER);
    let (_, _, hi2) = f.lookup_box(&g, 0.0, 100.0, 0.0, AFFECTS_PHYSICS);
    assert_eq!(hi[1], f64::INFINITY);
    assert!((hi2[1] - 300.0).abs() < 1e-6);
}

#[test]
fn batched_lookups_ask_for_the_kind_of_mover() {
    let (_w, g, f) = field(vec![vol_brush(
        "V",
        [0.0, 400.0, 0.0],
        [800.0, 800.0, 800.0],
        &[
            ("gravity_direction", s("up")),
            ("gravity_affects_physics", Value::Bool(false)),
        ],
    )]);
    for n in [4, 200] {
        let pts = vec![[0.0, 400.0, 0.0]; n];
        let mut out = GravityBoxes::default();
        f.gravity_boxes(&g, &pts, AFFECTS_PHYSICS, &mut out);
        assert!(!out.inside.iter().any(|&b| b));
        f.gravity_boxes(&g, &pts, AFFECTS_PLAYER, &mut out);
        assert!(out.inside.iter().all(|&b| b));
    }
}

// -- test_gravity_volume_review.py (the lookup side) ----------------------------------

#[test]
fn a_volume_switched_on_in_a_bodys_cell_is_asked_again() {
    // `test_a_volume_switched_on_in_a_bodys_cell_pulls_it_once_it_flies_in`:
    // an answer is kept for its box while the volume there is off; the
    // Enable moves the version, so the body asks again and is pulled.
    let (w, g, mut f) = field(vec![vol_brush(
        "T",
        [300.0, 400.0, 300.0],
        [100.0, 100.0, 100.0],
        &[
            ("gravity_direction", s("east")),
            ("gravity_enabled", Value::Bool(false)),
        ],
    )]);
    let mut out = GravityBoxes::default();
    f.gravity_boxes(&g, &[[100.0, 480.0, 300.0]], AFFECTS_PHYSICS, &mut out);
    assert!(!out.inside[0]);
    assert!(
        out.hi[0][0] >= 300.0,
        "the answer holds over the off volume"
    );
    let before = f.version;
    let h = handle(&w, "T");
    assert_eq!(
        f.handle_input(h, "Enable", "", None),
        InputOutcome::Taken {
            fire: Some(("OnEnabled", None))
        }
    );
    assert!(f.version > before);
    f.update(DT, &g, &w, &Solve);
    assert_eq!(
        f.changed,
        vec![h],
        "an instant change is this tick's change"
    );
    f.gravity_boxes(&g, &[[300.0, 400.0, 300.0]], AFFECTS_PHYSICS, &mut out);
    assert!(out.inside[0]);
    assert_eq!((out.down[0], out.scale[0]), (dir("east"), 1.0));
}

// -- test_gravity_player.py ------------------------------------------------------------

fn player_world(extra: Vec<Map>) -> World {
    let mut brushes = vec![
        box_brush("Ceil", [0.0, 520.0, 0.0], [1000.0, 40.0, 1000.0], &[]),
        box_brush("Floor", [0.0, -20.0, 0.0], [1000.0, 40.0, 1000.0], &[]),
        box_brush("WallE", [520.0, 250.0, 0.0], [40.0, 500.0, 1000.0], &[]),
    ];
    brushes.extend(extra);
    world_of(brushes)
}

/// `_volume(direction)` as a gravity state (scale given).
fn state(direction: &str, scale: f64) -> GravityState {
    GravityState {
        down: dir(direction),
        scale,
        volume: Some(fio_world::Handle { slot: 9999, gen: 0 }),
        reorient: true,
    }
}

static NO_MOVERS: fio_physics::Moving = fio_physics::Moving::NONE;

fn scene<'a>(w: &'a World, grid: Option<&'a SpatialGrid>) -> Scene<'a> {
    Scene {
        world: w,
        grid,
        moving: &NO_MOVERS,
        runtime: &Still,
        terrain: None,
        solver: &Solve,
        gravity: None,
        zero_g: false,
    }
}

/// `_run(player, state, ticks, move, brushes, grid)`.
fn run(
    p: &mut Player,
    st: &GravityState,
    ticks: usize,
    input: MoveInput,
    w: &World,
    grid: Option<&SpatialGrid>,
) {
    let sc = scene(w, grid);
    for _ in 0..ticks {
        gravity_frame::step_player_with(p, st, DT, -800.0, input, &sc, &Extras::default());
    }
}

fn approx3(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= tol)
}

#[test]
fn each_frame_is_a_rotation_whose_down_is_the_volumes() {
    for name in ["up", "north", "south", "east", "west"] {
        let f = frame_for(dir(name)).unwrap();
        let m = f.m;
        let det = m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6])
            + m[2] * (m[3] * m[7] - m[4] * m[6]);
        assert_eq!(det, 1.0, "{name}");
        assert_eq!(f.to_world(0.0, -1.0, 0.0).map(|c| c + 0.0), dir(name));
        for i in 0..3 {
            for j in 0..3 {
                assert_eq!(f.mt[3 * i + j], m[3 * j + i]);
            }
        }
    }
}

#[test]
fn the_worlds_gravity_has_no_frame() {
    assert!(frame_for(dir("down")).is_none());
}

#[test]
fn up_gravity_stands_the_player_on_the_ceiling() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    run(
        &mut p,
        &state("up", 1.0),
        240,
        MoveInput::default(),
        &w,
        None,
    );
    assert_eq!(p.gravity_frame, frame_for(dir("up")));
    assert!(p.on_ground);
    assert_eq!(
        p.ground_object,
        Some(Ground::Brush(handle(&w, "Ceil"))),
        "the brush, not a copy"
    );
    assert!(
        (p.pos.y as f64 - (500.0 - p.height / 2.0)).abs() < 0.05,
        "{}",
        p.pos.y
    );
    let (eye, _f, up) = view_basis(&p);
    assert!(approx3(
        [up.x as f64, up.y as f64, up.z as f64],
        [0.0, -1.0, 0.0],
        1e-6
    ));
    assert!(eye.y < p.pos.y);
}

#[test]
fn east_gravity_stands_the_player_on_the_east_wall() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    run(
        &mut p,
        &state("east", 1.0),
        240,
        MoveInput::default(),
        &w,
        None,
    );
    assert!(p.on_ground);
    assert_eq!(p.ground_object, Some(Ground::Brush(handle(&w, "WallE"))));
    assert!(
        (p.pos.x as f64 - (500.0 - p.height / 2.0)).abs() < 0.05,
        "{}",
        p.pos.x
    );
}

#[test]
fn walking_on_the_ceiling_goes_where_the_player_looks() {
    let w = player_world(vec![]);
    let st = state("up", 1.0);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    run(&mut p, &st, 120, MoveInput::default(), &w, None);
    let start = p.pos;
    let (_, fwd, _) = view_basis(&p);
    run(&mut p, &st, 60, MoveInput::forward(), &w, None);
    let moved = p.pos - start;
    assert!(moved.dot(fwd) > 100.0);
    assert!(p.on_ground);
}

#[test]
fn turning_keeps_where_the_player_looks() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.3, true);
    p.pitch = 0.2;
    let before = view_vectors(p.angle, p.pitch, None).0;
    run(
        &mut p,
        &state("east", 1.0),
        1,
        MoveInput::default(),
        &w,
        None,
    );
    let after = view_vectors(p.angle, p.pitch, p.gravity_frame.as_ref()).0;
    assert!(approx3(after, before, 1e-6));
}

#[test]
fn the_view_rolls_round_to_the_new_up() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    run(&mut p, &state("up", 1.0), 3, MoveInput::default(), &w, None);
    assert!(p.view_up.unwrap()[1] > -0.99, "still rolling");
    run(
        &mut p,
        &state("up", 1.0),
        60,
        MoveInput::default(),
        &w,
        None,
    );
    assert!(approx3(p.view_up.unwrap(), [0.0, -1.0, 0.0], 1e-9));
}

#[test]
fn zero_g_floats_and_drifts() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    let y0 = p.pos.y as f64;
    run(
        &mut p,
        &state("up", 0.0),
        60,
        MoveInput::forward(),
        &w,
        None,
    );
    assert!(!p.on_ground);
    assert!((p.pos.y as f64 - y0).abs() < 1.0);
    assert!(fio_physics::num::glm_length(p.velocity) > 50.0);
}

#[test]
fn leaving_the_volume_puts_the_player_back_on_the_worlds_path() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    run(
        &mut p,
        &state("up", 1.0),
        120,
        MoveInput::default(),
        &w,
        None,
    );
    run(
        &mut p,
        &GravityState::WORLD,
        240,
        MoveInput::default(),
        &w,
        None,
    );
    assert!(p.gravity_frame.is_none() && p.view_up.is_none());
    assert!(p.on_ground);
    assert_eq!(p.ground_object, Some(Ground::Brush(handle(&w, "Floor"))));
}

#[test]
fn no_turn_without_room_the_pull_waits() {
    let mut w = world_of(vec![
        box_brush("W", [-60.0, 250.0, 0.0], [40.0, 500.0, 2000.0], &[]),
        box_brush("E", [60.0, 250.0, 0.0], [40.0, 500.0, 2000.0], &[]),
        box_brush("Floor", [0.0, -20.0, 0.0], [1000.0, 40.0, 1000.0], &[]),
    ]);
    let g = grid_of(&mut w);
    let mut p = Player::new(0.0, 0.0, 0.0, true);
    p.pos = fio_math::Vec3::new(0.0, 250.0, 0.0);
    run(
        &mut p,
        &state("east", 1.0),
        1,
        MoveInput::default(),
        &w,
        Some(&g),
    );
    assert!(p.gravity_frame.is_none());
    assert!(p.velocity.x > 0.0);
}

#[test]
fn a_portal_carries_the_whole_view_and_rolls_to_the_new_floor() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    let flip = |d: [f64; 3]| [-d[0], -d[1], d[2]];
    carry_view_through(&mut p, flip, &state("up", 1.0), &scene(&w, None));
    assert_eq!(p.gravity_frame, frame_for(dir("up")));
    let fwd = view_vectors(p.angle, p.pitch, p.gravity_frame.as_ref()).0;
    assert!(approx3(fwd, [0.0, 0.0, 1.0], 1e-6));
    assert!(approx3(p.view_up.unwrap(), [0.0, -1.0, 0.0], 1e-9));
}

#[test]
fn a_kinematic_tick_in_a_turned_frame_does_not_read_an_unwritten_push() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, false);
    run(
        &mut p,
        &state("east", 1.0),
        3,
        MoveInput::forward(),
        &w,
        None,
    );
    assert_eq!(p.gravity_frame, frame_for(dir("east")));
    assert_eq!(p.push_velocity, fio_math::Vec3::ZERO);
}

#[test]
fn a_physical_tick_carries_its_push_out_into_the_world() {
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    run(
        &mut p,
        &state("east", 1.0),
        5,
        MoveInput::default(),
        &w,
        None,
    );
    assert!(
        p.push_velocity.x > 0.0,
        "falling toward the east wall is +x"
    );
    assert!(p.push_velocity.y.abs() < 1e-6);
    let held = p.push_velocity;
    p.physics_enabled = false;
    run(
        &mut p,
        &state("east", 1.0),
        1,
        MoveInput::default(),
        &w,
        None,
    );
    assert_eq!(p.push_velocity, held);
}

#[test]
fn the_roll_never_hands_lookat_an_up_along_the_view() {
    let east = frame_for(dir("east")).unwrap();
    let (start, goal) = ([0.0, 1.0, 0.0], east.up);
    let k = 10.0;
    let t = k * DT / ROLL_TIME;
    let forward =
        gravity_frame::rotate_towards(start, goal, [0.0, 0.0, 1.0], t * t * (3.0 - 2.0 * t));
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    let (angle, pitch) = angles_of(forward, Some(&east)).unwrap();
    p.angle = angle.unwrap();
    p.pitch = pitch;
    p.gravity_frame = Some(east);
    p.view_up = Some(start);
    p.gravity_roll = Some((start, 0.0));
    let mut seen: f64 = 0.0;
    for _ in 0..((ROLL_TIME / DT) as usize + 2) {
        gravity_frame::advance_roll(&mut p, DT);
        let (eye, fwd, up) = view_basis(&p);
        let shown = p.view_up.unwrap();
        let n = (shown[0] * shown[0] + shown[1] * shown[1] + shown[2] * shown[2]).sqrt();
        let f = [fwd.x as f64, fwd.y as f64, fwd.z as f64];
        seen = seen.max(((f[0] * shown[0] + f[1] * shown[1] + f[2] * shown[2]) / n).abs());
        assert!((fwd.dot(up) as f64).abs() <= 0.999 + 1e-6);
        let h = p.view_height();
        let want = [
            p.pos.x as f64 + shown[0] * h,
            p.pos.y as f64 + shown[1] * h,
            p.pos.z as f64 + shown[2] * h,
        ];
        assert!(approx3(
            [eye.x as f64, eye.y as f64, eye.z as f64],
            want,
            1e-3
        ));
    }
    assert!(seen > 0.999, "the case did come up");
}

#[test]
fn the_step_only_turns_where_there_is_room() {
    // `step_player`'s update is run in the frame and carried back: with a
    // stand-in update that only records, the player is carried in and out.
    let w = player_world(vec![]);
    let mut p = Player::new(0.0, 250.0, 0.0, true);
    let at = p.pos;
    let mut seen = None;
    step_player(
        &mut p,
        &state("east", 1.0),
        DT,
        -800.0,
        &scene(&w, None),
        |pl, frame, zero_g, gravity| {
            seen = Some((frame, zero_g, gravity, pl.pos));
        },
    );
    let (frame, zero_g, gravity, local) = seen.unwrap();
    assert_eq!(frame, frame_for(dir("east")));
    assert!(!zero_g && gravity == -800.0);
    assert_eq!(frame.unwrap().vec_to_world(local), at);
    assert_eq!(p.pos, at, "carried back exactly");
}
