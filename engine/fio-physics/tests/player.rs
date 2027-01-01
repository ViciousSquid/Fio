//! Ported from tests/physics/test_player_collision.py and
//! tests/physics/test_quake2_movement.py (the headless player tests).

mod common;

use std::f64::consts::PI;

use common::*;
use fio_geometry::Solve;
use fio_json::{Map, Value};
use fio_physics::constants::*;
use fio_physics::grid::scenery_handle;
use fio_physics::player::Ground;
use fio_physics::rules::SV_GRAVITY;
use fio_physics::{
    Extras, FlatTerrain, MeshProxy, MeshWorld, MoveInput, Player, Scene, SpatialGrid, Still,
};

const DT: f64 = 1.0 / 60.0;

fn floor_brush(props: &[(&str, Value)]) -> Map {
    box_brush("floor", [0.0, -100.0, 0.0], [2000.0, 40.0, 2000.0], props)
}

fn player_at(x: f64, y: f64, z: f64) -> Player {
    let mut p = Player::new(x, z, 0.0, true);
    p.pos.y = y as f32;
    p
}

/// `run(player, brushes, steps, move, jump, grid, sprint)`.
fn run(p: &mut Player, brushes: &[Map], steps: usize, input: MoveInput, grid: bool) {
    let mut w = world_of(brushes.to_vec());
    let g = if grid { Some(grid_of(&mut w)) } else { None };
    let mut r = Run::new(&w);
    r.grid = g.as_ref();
    r.frames(p, steps, input);
}

// --- Horizontal movement (test_player_collision.py) ----------------------------------

fn walked_into(wall_props: &[(&str, Value)], grid: bool) -> f64 {
    let wall = box_brush("wall", [100.0, 0.0, 0.0], [40.0, 200.0, 400.0], wall_props);
    let world = vec![floor_brush(&[]), wall];
    let mut p = player_at(0.0, 0.0, 0.0);
    run(&mut p, &world, 30, MoveInput::default(), grid);
    assert!(p.on_ground, "fixture is wrong: the player never landed");
    // Python: move=(1, 0) and angle 0 -> right_vec (1, 0, -0) * smove... the
    // test drives move_dir.x = 1 with angle 0: east (+x).
    run(&mut p, &world, 30, mv(1.0, 0.0), grid);
    p.pos.x as f64
}

// test_a_solid_wall_stops_horizontal_movement
#[test]
fn a_solid_wall_stops_horizontal_movement() {
    for grid in [false, true] {
        assert!(walked_into(&[], grid) < 70.0);
    }
}

// test_a_non_solid_brush_never_stops_horizontal_movement
#[test]
fn a_non_solid_brush_never_stops_horizontal_movement() {
    for grid in [false, true] {
        for props in [
            vec![("is_water", t())],
            vec![("hidden", t())],
            vec![("disabled", t())],
            vec![("is_trigger", t())],
        ] {
            assert!(walked_into(&props, grid) > 80.0, "{props:?} grid={grid}");
        }
    }
}

// test_a_hidden_mover_blocks_neither_axis
#[test]
fn a_hidden_mover_blocks_neither_axis() {
    let mover = box_brush(
        "lift",
        [100.0, 0.0, 0.0],
        [40.0, 200.0, 400.0],
        &[("is_mover", t()), ("hidden", t())],
    );
    let w = world_of(vec![mover]);
    let grid = SpatialGrid::new(); // an empty grid, as the Python test passes
    let mut p = player_at(0.0, 0.0, 0.0);
    p.physics_enabled = false;
    let movers = vec![handle(&w, "lift")];
    let scene = Scene {
        world: &w,
        grid: Some(&grid),
        moving: &fio_physics::Moving::new(&movers, &[]),
        runtime: &Still,
        terrain: None,
        solver: &Solve,
        gravity: None,
        zero_g: false,
    };
    for _ in 0..30 {
        p.update(DT, mv(1.0, 0.0), &scene);
    }
    assert!(p.pos.x as f64 > 90.0);
}

// --- Vertical movement ------------------------------------------------------------------

// test_the_player_lands_on_a_floor
#[test]
fn the_player_lands_on_a_floor() {
    for grid in [false, true] {
        let floor = floor_brush(&[]);
        let mut w = world_of(vec![floor]);
        let g = if grid { Some(grid_of(&mut w)) } else { None };
        let mut r = Run::new(&w);
        r.grid = g.as_ref();
        let mut p = player_at(0.0, 200.0, 0.0);
        r.frames(&mut p, 180, MoveInput::default());
        assert!(p.on_ground);
        assert_eq!(p.ground_object, Some(Ground::Brush(handle(&w, "floor"))));
        let top = -100.0 + 20.0;
        assert!((feet(&p) - top).abs() < 1.0);
    }
}

// test_the_player_falls_through_a_non_solid_floor
#[test]
fn the_player_falls_through_a_non_solid_floor() {
    for props in [
        vec![("is_water", t())],
        vec![("hidden", t())],
        vec![("is_trigger", t())],
    ] {
        let mut p = player_at(0.0, 200.0, 0.0);
        run(
            &mut p,
            &[floor_brush(&props)],
            60,
            MoveInput::default(),
            false,
        );
        assert!(!p.on_ground);
        assert!((p.pos.y as f64) < 100.0);
    }
}

// test_a_step_is_climbed_and_a_wall_is_not
#[test]
fn a_step_is_climbed_and_a_wall_is_not() {
    let top = -100.0 + 20.0;
    let walk_into = |height: f64| {
        let obstacle = box_brush(
            "step",
            [120.0, top + height * 0.5 - 20.0, 0.0],
            [60.0, height, 400.0],
            &[],
        );
        let mut p = player_at(0.0, 0.0, 0.0);
        run(
            &mut p,
            &[floor_brush(&[]), obstacle],
            120,
            mv(1.0, 0.0),
            false,
        );
        p
    };
    assert!(walk_into(24.0).pos.x as f64 > 100.0);
    assert!((walk_into(200.0).pos.x as f64) < 100.0);
}

// --- Waterjump ----------------------------------------------------------------------------

fn waterjump_rise(ledge: Option<&[(&str, Value)]>) -> f64 {
    let pool = box_brush(
        "pool",
        [0.0; 3],
        [400.0, 200.0, 400.0],
        &[("is_water", t())],
    );
    let mut brushes = vec![pool];
    if let Some(props) = ledge {
        brushes.push(box_brush(
            "ledge",
            [260.0, -90.0, 0.0],
            [120.0, 260.0, 400.0],
            props,
        ));
    }
    let w = world_of(brushes);
    let r = Run::new(&w);
    let mut p = player_at(150.0, 0.0, 0.0);
    r.frames(&mut p, 1, MoveInput::default());
    assert!(p.in_water);
    r.frames(
        &mut p,
        1,
        MoveInput {
            x: 1.0,
            jump: true,
            ..Default::default()
        },
    );
    p.velocity.y as f64
}

// test_a_waterjump_launches_the_player_at_a_reachable_ledge,
// test_a_waterjump_ignores_a_ledge_that_is_not_solid
#[test]
fn waterjump() {
    assert!(waterjump_rise(Some(&[])) > waterjump_rise(None) + 100.0);
    for props in [
        vec![("hidden", t())],
        vec![("is_trigger", t())],
        vec![("is_water", t())],
    ] {
        assert_eq!(waterjump_rise(Some(&props)), waterjump_rise(None));
    }
}

// --- Quake-style movement feel (test_player_collision.py) ---------------------------------

struct Fixture {
    w: fio_world::World,
}

impl Fixture {
    fn floor() -> Self {
        Fixture {
            w: world_of(vec![floor_brush(&[])]),
        }
    }
    fn run(&self, p: &mut Player, n: usize, input: MoveInput) {
        Run::new(&self.w).frames(p, n, input);
    }
    fn settled(&self) -> Player {
        let mut p = player_at(0.0, 0.0, 0.0);
        self.run(&mut p, 60, MoveInput::default());
        assert!(p.on_ground);
        p
    }
}

// test_held_sprint_raises_ground_speed_and_releases_cleanly
#[test]
fn held_sprint() {
    let f = Fixture::floor();
    let mut p = f.settled();
    f.run(&mut p, 60, mv(0.0, 1.0));
    let normal = hspeed(&p);
    assert!(normal > p.speed * 0.9);
    f.run(
        &mut p,
        60,
        MoveInput {
            z: 1.0,
            sprint: true,
            ..Default::default()
        },
    );
    let sprint = hspeed(&p);
    assert!(sprint > normal * 1.4);
    assert!(sprint <= p.speed * 1.5 + 1.0);
    f.run(&mut p, 60, mv(0.0, 1.0));
    let released = hspeed(&p);
    assert!(released < sprint && released > p.speed * 0.9);
}

// test_ground_movement_accelerates_instead_of_snapping_to_speed
#[test]
fn ground_movement_accelerates() {
    let f = Fixture::floor();
    let mut p = f.settled();
    f.run(&mut p, 1, mv(0.0, 1.0));
    let first = hspeed(&p);
    f.run(&mut p, 1, mv(0.0, 1.0));
    let second = hspeed(&p);
    assert!(0.0 < first && first < second && second < p.speed);
}

// test_ground_friction_brings_the_player_to_rest
#[test]
fn friction_brings_to_rest() {
    let f = Fixture::floor();
    let mut p = f.settled();
    f.run(&mut p, 60, mv(0.0, 1.0));
    assert!(hspeed(&p) > p.speed * 0.9);
    f.run(&mut p, 30, MoveInput::default());
    assert!(hspeed(&p) < 1.0);
}

// test_air_movement_preserves_forward_momentum_while_strafing
#[test]
fn air_movement_keeps_momentum() {
    let f = Fixture::floor();
    let mut p = f.settled();
    f.run(&mut p, 60, mv(0.0, 1.0));
    let fwd = hspeed(&p);
    f.run(
        &mut p,
        1,
        MoveInput {
            z: 1.0,
            jump: true,
            ..Default::default()
        },
    );
    assert!(!p.on_ground);
    f.run(&mut p, 6, mv(1.0, 0.0));
    assert!(p.velocity.x > 0.0);
    assert!(p.velocity.z as f64 > fwd * 0.8);
}

// test_holding_jump_does_not_auto_bunny_hop_on_landing
#[test]
fn holding_jump_does_not_bunny_hop() {
    let f = Fixture::floor();
    let mut p = f.settled();
    let jump = MoveInput {
        jump: true,
        ..Default::default()
    };
    f.run(&mut p, 1, jump);
    assert!(!p.on_ground);
    f.run(&mut p, 120, jump);
    assert!(p.on_ground);
    assert!((p.velocity.y as f64).abs() < 0.001);
    f.run(&mut p, 1, jump);
    assert!(p.on_ground);
    f.run(&mut p, 1, MoveInput::default());
    f.run(&mut p, 1, jump);
    assert!(!p.on_ground);
}

// --- test_quake2_movement.py ---------------------------------------------------------------

fn q2_floor(top: f64) -> Map {
    box_brush("floor", [0.0, top - 20.0, 0.0], [4000.0, 40.0, 4000.0], &[])
}

struct Q2 {
    w: fio_world::World,
    gravity: Option<f64>,
}

impl Q2 {
    fn new(brushes: Vec<Map>) -> Self {
        Q2 {
            w: world_of(brushes),
            gravity: None,
        }
    }
    fn frames(&self, p: &mut Player, n: usize, input: MoveInput) {
        let mut r = Run::new(&self.w);
        r.gravity = self.gravity;
        r.frames(p, n, input);
    }
    /// `standing(world, x, angle)`: resting, facing +x.
    fn standing(&self, x: f64) -> Player {
        let mut p = Player::new(x, 0.0, PI / 2.0, true);
        p.pos.y = (p.half.y as f64 + 1.0) as f32;
        self.frames(&mut p, 30, MoveInput::default());
        assert!(p.on_ground);
        p
    }
}

fn close(a: f64, b: f64, rel: f64) -> bool {
    (a - b).abs() <= rel * b.abs()
}

// test_the_player_falls_by_the_live_worlds_gravity
#[test]
fn falls_by_the_live_gravity() {
    for g in [-800.0, -400.0] {
        let mut q = Q2::new(vec![]);
        q.gravity = Some(g);
        let mut p = Player::new(0.0, 0.0, PI, true);
        p.pos.y = 5000.0;
        q.frames(&mut p, 30, MoveInput::default());
        assert!(close(p.velocity.y as f64, g * 30.0 * DT, 1e-3));
    }
}

// test_ground_speeds
#[test]
fn ground_speeds() {
    for (m, sprint, expected) in [
        ((0.0, 1.0), false, CL_FORWARDSPEED),
        ((0.0, 1.0), true, PM_MAXSPEED),
        ((1.0, 1.0), false, 200.0f64.hypot(200.0)),
        ((1.0, 1.0), true, PM_MAXSPEED),
    ] {
        let q = Q2::new(vec![q2_floor(0.0)]);
        let mut p = q.standing(0.0);
        q.frames(
            &mut p,
            120,
            MoveInput {
                x: m.0,
                z: m.1,
                sprint,
                ..Default::default()
            },
        );
        assert!(
            close(hspeed(&p), expected, 1e-3),
            "{m:?} {sprint}: {}",
            hspeed(&p)
        );
    }
}

// test_the_first_frame_of_a_walk_adds_accelerate_times_wish_speed,
// test_friction_takes_six_times_speed_per_second,
// test_below_stopspeed_friction_works_as_if_at_stopspeed,
// test_looking_down_shortens_a_walk_by_a_third_of_the_pitch
#[test]
fn acceleration_and_friction_rules() {
    let q = Q2::new(vec![q2_floor(0.0)]);
    let mut p = q.standing(0.0);
    q.frames(&mut p, 1, mv(0.0, 1.0));
    assert!(close(
        hspeed(&p),
        PM_ACCELERATE * DT * CL_FORWARDSPEED,
        1e-3
    ));

    let mut p = q.standing(0.0);
    q.frames(
        &mut p,
        120,
        MoveInput {
            z: 1.0,
            sprint: true,
            ..Default::default()
        },
    );
    let before = hspeed(&p);
    q.frames(&mut p, 1, MoveInput::default());
    assert!(close(hspeed(&p), before * (1.0 - PM_FRICTION * DT), 1e-3));

    let mut p = q.standing(0.0);
    p.velocity.z = 50.0;
    q.frames(&mut p, 1, MoveInput::default());
    assert!(close(
        hspeed(&p),
        50.0 - PM_STOPSPEED * PM_FRICTION * DT,
        1e-3
    ));

    let mut p = q.standing(0.0);
    p.pitch = -1.2;
    q.frames(&mut p, 120, mv(0.0, 1.0));
    assert!(close(hspeed(&p), CL_FORWARDSPEED * 0.4f64.cos(), 1e-3));
}

// test_a_jump_peaks_about_46_units_up
#[test]
fn a_jump_peaks_about_46_up() {
    let q = Q2::new(vec![q2_floor(0.0)]);
    let mut p = q.standing(0.0);
    let start = feet(&p);
    let mut peak = start;
    let jump = MoveInput {
        jump: true,
        ..Default::default()
    };
    q.frames(&mut p, 1, jump);
    for _ in 0..60 {
        q.frames(&mut p, 1, jump);
        peak = peak.max(feet(&p));
    }
    let ideal = JUMP_STRENGTH * JUMP_STRENGTH / (2.0 * SV_GRAVITY);
    assert!((peak - start - ideal).abs() <= 3.0, "{}", peak - start);
}

// test_a_hard_landing_locks_out_jumping_briefly, test_a_soft_landing_does_not_lock_out_jumping,
// test_jump_pressed_in_the_air_fires_on_landing
#[test]
fn landing_lockout_and_air_press() {
    let q = Q2::new(vec![q2_floor(0.0)]);
    let mut p = Player::new(0.0, 0.0, PI, true);
    p.pos.y = (p.half.y as f64 + 120.0) as f32;
    for _ in 0..60 {
        q.frames(&mut p, 1, MoveInput::default());
        if p.on_ground {
            break;
        }
    }
    assert!(p.landing);
    let jump = MoveInput {
        jump: true,
        ..Default::default()
    };
    q.frames(&mut p, 1, jump);
    assert!(p.velocity.y <= 0.0);
    q.frames(&mut p, 1, MoveInput::default());
    q.frames(
        &mut p,
        (PM_LAND_TIME * 2.0 / DT) as usize + 1,
        MoveInput::default(),
    );
    q.frames(&mut p, 1, jump);
    assert!(p.velocity.y > 0.0);

    let mut p = Player::new(0.0, 0.0, PI, true);
    p.pos.y = (p.half.y as f64 + 10.0) as f32;
    q.frames(&mut p, 30, MoveInput::default());
    assert!(p.on_ground && !p.landing);

    let mut p = Player::new(0.0, 0.0, PI, true);
    p.pos.y = (p.half.y as f64 + 20.0) as f32;
    q.frames(&mut p, 1, MoveInput::default());
    let mut jumped = false;
    for _ in 0..60 {
        q.frames(&mut p, 1, jump);
        jumped |= p.velocity.y as f64 > 100.0;
    }
    assert!(jumped);
}

fn walk_at_ledge(height: f64, jump: bool) -> (Player, f64) {
    let ledge = box_brush(
        "ledge",
        [1100.0, height * 0.5, 0.0],
        [2000.0, height, 400.0],
        &[],
    );
    let q = Q2::new(vec![q2_floor(0.0), ledge]);
    let mut p = q.standing(0.0);
    q.frames(&mut p, 90, mv(0.0, 1.0));
    if jump {
        q.frames(
            &mut p,
            90,
            MoveInput {
                z: 1.0,
                jump: true,
                ..Default::default()
            },
        );
    }
    (p, height)
}

// test_an_18_unit_step_is_walked_up_and_a_20_unit_one_is_not,
// test_a_jump_lands_on_a_ledge_a_step_above_its_peak
#[test]
fn steps_and_ledges() {
    let (p, top) = walk_at_ledge(18.0, false);
    assert!((feet(&p) - top).abs() <= 0.5);
    let (p, top) = walk_at_ledge(20.0, false);
    assert!(feet(&p) < top);
    let (p, top) = walk_at_ledge(60.0, true);
    assert!((feet(&p) - top).abs() <= 0.5, "{} vs {top}", feet(&p));
    let (p, top) = walk_at_ledge(70.0, true);
    assert!(feet(&p) < top);
}

// --- Steps that do not lie along the axes (Rust only) --------------------------------

/// `boxes` turned about the origin, each a solid with planes then.
fn turned(boxes: Vec<Map>, degrees: f64) -> Vec<Map> {
    let turn = |mut b: Map| {
        let up = fio_math::DVec3::Y;
        let pivot = Some(fio_math::DVec3::ZERO);
        assert!(fio_geometry::brush::rotate_brush(
            &mut b, degrees, up, pivot
        ));
        b
    };
    boxes.into_iter().map(turn).collect()
}

/// A flight going up along +x from x = 100, `n` steps 28 deep, each as high
/// as it reaches from the floor and going on to x = 1000, and what `more`
/// there is; all of it turned, on a floor that is a box.
fn flight(rise: f64, n: usize, degrees: f64, more: Vec<Map>) -> Q2 {
    let mut all: Vec<Map> = (0..n)
        .map(|i| {
            let (from, top) = (100.0 + 28.0 * i as f64, rise * (i + 1) as f64);
            box_brush(
                &format!("step{i}"),
                [(from + 1000.0) / 2.0, top / 2.0, 0.0],
                [1000.0 - from, top, 800.0],
                &[],
            )
        })
        .collect();
    all.extend(more);
    let mut all = turned(all, degrees);
    all.push(q2_floor(0.0));
    Q2::new(all)
}

/// Where the player is along the flight and across it.
fn along(p: &Player, degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    let (x, z) = (p.pos.x as f64, p.pos.z as f64);
    [x * c - z * s, x * s + z * c]
}

/// The way that looks `off` degrees beside the way up the flight.
fn facing(degrees: f64, off: f64) -> f64 {
    (90.0 + degrees + off).to_radians()
}

/// Ticks of going forward: neither into a step nor up more than one at a
/// time, as high as the steps under the middle of the player at the least.
fn climb(q: &Q2, p: &mut Player, ticks: usize, rise: f64, n: usize, degrees: f64) {
    for t in 0..ticks {
        let before = feet(p);
        q.frames(p, 1, mv(0.0, 1.0));
        let under = ((along(p, degrees)[0] - 100.0) / 28.0).ceil();
        let least = under.clamp(0.0, n as f64) * rise;
        assert!(
            feet(p) >= least - 0.01 && feet(p) <= before + rise + 0.01,
            "{degrees} degrees, tick {t}: {before} to {} over {least}",
            feet(p)
        );
    }
}

const TURNS: [f64; 4] = [0.0, 30.0, 45.0, 67.0];

#[test]
fn a_turned_flight_is_climbed_and_descended_as_a_straight_one() {
    for rise in [12.0, 18.0] {
        let mut ends = Vec::new();
        for degrees in TURNS {
            for off in [0.0, 25.0] {
                let q = flight(rise, 8, degrees, vec![]);
                let mut p = q.standing(0.0);
                p.angle = facing(degrees, off);
                climb(&q, &mut p, 130, rise, 8, degrees);
                assert!((feet(&p) - 8.0 * rise).abs() < 0.01 && p.on_ground);
                if off == 0.0 {
                    ends.push(along(&p, degrees)[0]);
                    assert!(along(&p, degrees)[1].abs() < 0.1);
                }
                p.angle = facing(degrees, off + 180.0);
                climb(&q, &mut p, 160, rise, 8, degrees);
                assert!(feet(&p).abs() < 0.01 && p.on_ground, "{}", feet(&p));
            }
        }
        assert!(
            ends.iter().all(|e| (e - ends[0]).abs() < 4.0),
            "as far in the time: {ends:?}"
        );
    }
}

#[test]
fn a_turned_flight_between_walls_is_climbed_pressing_on_one() {
    let wall = |name: &str, z: f64| box_brush(name, [500.0, 200.0, z], [1000.0, 400.0, 20.0], &[]);
    for degrees in TURNS {
        for off in [-40.0, -10.0, 10.0, 40.0] {
            let walls = vec![wall("left", 70.0), wall("right", -70.0)];
            let q = flight(18.0, 8, degrees, walls);
            let mut p = q.standing(0.0);
            p.angle = facing(degrees, off);
            climb(&q, &mut p, 200, 18.0, 8, degrees);
            assert!((feet(&p) - 144.0).abs() < 0.01, "{degrees} {off}");
            assert!(along(&p, degrees)[1].abs() < 60.0 - 24.9);
        }
    }
}

#[test]
fn a_turned_step_too_high_or_with_no_room_above_stops_the_player() {
    let stops = |rise: f64, degrees: f64, more: Vec<Map>| {
        let q = flight(rise, 1, degrees, more);
        let mut p = q.standing(0.0);
        p.angle = facing(degrees, 0.0);
        q.frames(&mut p, 120, mv(0.0, 1.0));
        assert!(feet(&p) < 0.01 || (feet(&p) - rise).abs() < 0.01);
        assert_eq!(feet(&p) < 0.01, along(&p, degrees)[0] < 75.1);
        feet(&p) < 0.01
    };
    // Over the step, its underside so far above the floor.
    let ceiling = |under: f64| {
        let size = [300.0, 40.0, 400.0];
        vec![box_brush("ceiling", [250.0, under + 20.0, 0.0], size, &[])]
    };
    for degrees in TURNS {
        assert!(!stops(18.0, degrees, vec![]));
        assert!(stops(19.0, degrees, vec![]));
        assert!(stops(24.0, degrees, vec![]));
        assert!(!stops(18.0, degrees, ceiling(118.5)));
        assert!(stops(18.0, degrees, ceiling(117.5)));
    }
}

/// A block no higher than a step, but its near side leans: steeper than
/// ground, there is nowhere to stand on it. (A ramp's side, where it is low,
/// is stepped onto; where it is high it is a wall.)
#[test]
fn only_what_can_be_stood_on_is_stepped_onto() {
    let wedge = |degrees: f64| {
        let (s, c) = degrees.to_radians().sin_cos();
        let mut b = angled_brush(
            "wedge",
            [250.0, 8.0, 0.0],
            [300.0, 16.0, 400.0],
            [-s, c, 0.0],
            Some(-140.0 * s),
        );
        assert!(fio_geometry::build_collision_mesh(&mut b, &Solve).is_some());
        b
    };
    let q = Q2::new(vec![q2_floor(0.0), wedge(60.0)]);
    let mut p = q.standing(0.0);
    q.frames(&mut p, 60, mv(0.0, 1.0));
    assert!(feet(&p) < 1.0, "{}", feet(&p));
    // Up +x at 30 degrees, met from +z.
    for (x, up) in [(15.0, true), (120.0, false)] {
        let q = Q2::new(vec![q2_floor(0.0), ramp(30.0)]);
        let mut p = Player::new(x, 300.0, PI, true);
        p.pos.y = p.half.y;
        q.frames(&mut p, 45, mv(0.0, 1.0));
        assert_eq!(feet(&p) > 5.0, up, "at {x}: {}", feet(&p));
    }
}

fn ramp(degrees: f64) -> Map {
    let rad = degrees.to_radians();
    let mut b = angled_brush(
        "ramp",
        [200.0, 100.0, 0.0],
        [400.0, 200.0, 400.0],
        [-rad.sin(), rad.cos(), 0.0],
        Some(0.0),
    );
    assert!(fio_geometry::build_collision_mesh(&mut b, &Solve).is_some());
    b
}

// test_a_gentle_slope_is_ground_and_is_walked_up
#[test]
fn a_gentle_slope_is_walked_up() {
    let q = Q2::new(vec![q2_floor(0.0), ramp(30.0)]);
    let mut p = q.standing(-60.0);
    q.frames(&mut p, 90, mv(0.0, 1.0));
    assert!(feet(&p) > 40.0, "{}", feet(&p));
}

// test_a_slope_steeper_than_45_degrees_is_not_ground
#[test]
fn a_steep_slope_is_not_ground() {
    let q = Q2::new(vec![q2_floor(0.0), ramp(60.0)]);
    let ramp_h = handle(&q.w, "ramp");
    let mut p = Player::new(60.0, 0.0, PI / 2.0, true);
    p.pos.y = 300.0;
    for _ in 0..120 {
        q.frames(&mut p, 1, MoveInput::default());
        assert_ne!(
            p.ground_object,
            Some(Ground::Brush(ramp_h)),
            "a 60 degree slope counted as ground"
        );
    }
}

// test_ducking_halves_the_hull_and_the_speed
#[test]
fn ducking_halves_hull_and_speed() {
    let q = Q2::new(vec![q2_floor(0.0)]);
    let mut p = q.standing(0.0);
    let before = feet(&p);
    q.frames(
        &mut p,
        120,
        MoveInput {
            z: 1.0,
            crouch: true,
            sprint: true,
            ..Default::default()
        },
    );
    assert!(p.ducked);
    assert!((p.height - p.stand_height * 0.5).abs() < 1e-9);
    assert!((feet(&p) - before).abs() <= 1.0);
    assert!(close(hspeed(&p), PM_DUCKSPEED, 1e-3));
    assert!(p.camera_height < p.stand_camera_height);
    q.frames(&mut p, 2, MoveInput::default());
    assert!(!p.ducked);
}

fn eye(p: &Player) -> f64 {
    p.pos.y as f64 + p.view_height()
}

// test_the_hull_ducks_at_once_and_the_view_follows_over_half_a_second
#[test]
fn view_follows_a_duck_over_half_a_second() {
    let q = Q2::new(vec![q2_floor(0.0)]);
    let mut p = q.standing(0.0);
    let stand_eye = eye(&p);
    let crouch = MoveInput {
        crouch: true,
        ..Default::default()
    };
    q.frames(&mut p, 1, crouch);
    assert!(p.ducked);
    let duck_eye = p.pos.y as f64 + p.camera_height;
    assert!((eye(&p) - stand_eye).abs() < 1e-6);
    let travel = stand_eye - duck_eye;
    let mut seen = Vec::new();
    for _ in 0..30 {
        q.frames(&mut p, 1, crouch);
        seen.push(eye(&p));
    }
    let mut prev = stand_eye;
    for s in &seen[..29] {
        assert!(prev > *s);
        prev = *s;
    }
    assert!((seen[14] - (stand_eye - travel * 0.5)).abs() < 1e-6);
    assert!(seen[28] > duck_eye);
    assert!((seen[29] - duck_eye).abs() < 1e-6);
    assert_eq!(p.view_offset, 0.0);
}

// test_standing_up_eases_the_view_back_over_half_a_second,
// test_letting_go_half_way_down_comes_back_in_half_the_time
#[test]
fn standing_up_eases_back() {
    let q = Q2::new(vec![q2_floor(0.0)]);
    let crouch = MoveInput {
        crouch: true,
        ..Default::default()
    };
    let mut p = q.standing(0.0);
    let stand_eye = eye(&p);
    q.frames(&mut p, 40, crouch);
    q.frames(&mut p, 1, MoveInput::default());
    assert!(!p.ducked);
    q.frames(&mut p, 29, MoveInput::default());
    assert!(eye(&p) < stand_eye);
    q.frames(&mut p, 1, MoveInput::default());
    assert!((eye(&p) - stand_eye).abs() < 1e-6);

    let mut p = q.standing(0.0);
    let stand_eye = eye(&p);
    q.frames(&mut p, 16, crouch);
    q.frames(&mut p, 1, MoveInput::default());
    q.frames(&mut p, 15, MoveInput::default());
    assert!(eye(&p) < stand_eye);
    q.frames(&mut p, 1, MoveInput::default());
    assert!((eye(&p) - stand_eye).abs() < 1e-6);
}

// test_the_view_through_the_camera_is_the_eased_eye
#[test]
fn the_camera_is_the_eased_eye() {
    let q = Q2::new(vec![q2_floor(0.0)]);
    let mut p = q.standing(0.0);
    q.frames(
        &mut p,
        10,
        MoveInput {
            crouch: true,
            ..Default::default()
        },
    );
    // The view matrix's eye: -R^T t of a rigid view matrix.
    let m = p.view_matrix().cols;
    let t = [m[3][0], m[3][1], m[3][2]];
    let eye_y = -(m[1][0] * t[0] + m[1][1] * t[1] + m[1][2] * t[2]);
    assert!((eye_y as f64 - eye(&p)).abs() < 1e-3);
    assert!(eye(&p) > p.pos.y as f64 + p.camera_height);
}

// test_a_ducked_player_fits_under_a_low_ceiling_and_stays_ducked_there
#[test]
fn ducked_player_fits_under_a_low_ceiling() {
    let ceiling = box_brush("ceiling", [300.0, 170.0, 0.0], [200.0, 200.0, 400.0], &[]);
    let q = Q2::new(vec![q2_floor(0.0), ceiling]);
    let mut p = q.standing(0.0);
    q.frames(&mut p, 240, mv(0.0, 1.0));
    assert!((p.pos.x as f64) < 200.0 - 25.0 + 0.5);
    let mut p = q.standing(0.0);
    q.frames(
        &mut p,
        180,
        MoveInput {
            z: 1.0,
            crouch: true,
            ..Default::default()
        },
    );
    assert!(200.0 < p.pos.x as f64 && (p.pos.x as f64) < 400.0);
    q.frames(&mut p, 2, MoveInput::default());
    assert!(p.ducked, "stood up into the ceiling");
}

// --- void, terrain, zero-g -------------------------------------------------------------------

// Player.leave_void: below the kill height with nothing under it, or a NaN.
#[test]
fn leaving_the_void_respawns() {
    let mut p = Player::new(0.0, 0.0, 0.0, true);
    p.pos.y = -3000.0;
    p.respawn_point = Some([1.0, 2.0, 3.0]);
    assert!(p.leave_void());
    assert_eq!((p.pos.x, p.pos.y, p.pos.z), (1.0, 2.0, 3.0));
    p.velocity.x = f32::NAN;
    assert!(p.leave_void());
    assert_eq!(p.velocity.x, 0.0);
    p.pos.y = 50.0;
    assert!(!p.leave_void());
}

// The player stands on a solid terrain and falls through one that is not
// (test_multi_terrain_collision.py::test_the_player_stands_on_the_second_terrain, one terrain).
#[test]
fn the_player_stands_on_solid_terrain() {
    for (solid, expect) in [(true, true), (false, false)] {
        let w = world_of(vec![]);
        let terrain = FlatTerrain {
            height: 10.0,
            solid,
        };
        let mut p = Player::new(0.0, 0.0, 0.0, true);
        p.pos.y = 200.0;
        let scene = Scene {
            world: &w,
            grid: None,
            moving: &fio_physics::Moving::NONE,
            runtime: &Still,
            terrain: Some(&terrain),
            solver: &Solve,
            gravity: None,
            zero_g: false,
        };
        for _ in 0..120 {
            p.update(DT, MoveInput::default(), &scene);
        }
        assert_eq!(p.on_ground, expect);
        if expect {
            assert_eq!(p.ground_object, Some(Ground::Terrain));
            assert!((feet(&p) - 10.0).abs() < 1e-3);
        }
    }
}

// Zero-g: no fall, thrust along the view, drag.
#[test]
fn zero_g_floats() {
    let w = world_of(vec![]);
    let mut p = Player::new(0.0, 0.0, 0.0, true);
    p.pos.y = 100.0;
    let scene = Scene {
        world: &w,
        grid: None,
        moving: &fio_physics::Moving::NONE,
        runtime: &Still,
        terrain: None,
        solver: &Solve,
        gravity: Some(0.0),
        zero_g: true,
    };
    for _ in 0..60 {
        p.update(DT, MoveInput::default(), &scene);
    }
    assert!((p.pos.y - 100.0).abs() < 1e-3);
    for _ in 0..60 {
        p.update(
            DT,
            MoveInput {
                jump: true,
                ..Default::default()
            },
            &scene,
        );
    }
    assert!(p.velocity.y > 100.0 && p.velocity.y < ZERO_G_MAX_SPEED as f32);
}

// Movers: a lift the player rides is collided where its runtime puts it,
// with and without the mover broad phase (_Reach): both must agree.
#[test]
fn riding_a_lift_and_the_reach_broad_phase_agree() {
    use fio_geometry::placement::Runtime;
    use fio_physics::RuntimeTable;
    let mut brushes = vec![q2_floor(0.0)];
    for i in 0..4 {
        brushes.push(box_brush(
            &format!("lift{i}"),
            [i as f64 * 1500.0, 8.0, 0.0],
            [200.0, 16.0, 200.0],
            &[("is_mover", t()), ("distance", Value::Float(256.0))],
        ));
    }
    let mut w = world_of(brushes);
    let lifts: Vec<_> = (0..4).map(|i| handle(&w, &format!("lift{i}"))).collect();
    let mut rt = RuntimeTable::default();
    let mut g = SpatialGrid::new();
    g.populate(&mut w, &rt, &Solve);
    let mut with_grid = Player::new(0.0, 0.0, 0.0, true);
    with_grid.pos.y = 80.0;
    let mut without = with_grid.clone();
    for tick in 0..240 {
        let y = 8.0 + (tick as f64).min(120.0);
        rt.set(lifts[0], Runtime::moved([0.0, y, 0.0]));
        g.sync(&mut w, &rt, &Solve);
        for (p, grid) in [(&mut with_grid, Some(&g)), (&mut without, None)] {
            let scene = Scene {
                world: &w,
                grid,
                moving: &fio_physics::Moving::new(&lifts, &[]),
                runtime: &rt,
                terrain: None,
                solver: &Solve,
                gravity: None,
                zero_g: false,
            };
            p.update(DT, MoveInput::default(), &scene);
        }
        assert_eq!(with_grid.pos, without.pos, "tick {tick}");
    }
    assert!(with_grid.on_ground);
    assert_eq!(with_grid.ground_object, Some(Ground::Brush(lifts[0])));
    assert!(
        (feet(&with_grid) - (8.0 + 120.0 + 8.0)).abs() < 1e-3,
        "{}",
        feet(&with_grid)
    );
}

#[test]
fn reach_pads_and_holds() {
    let (pad, turned, allowed) = fio_physics::player::reach_pads(50.0, 100.0, 50.0, 18.0, 80.0);
    assert_eq!(
        pad,
        [25.0 + 25.0 + 80.0, 50.0 + 25.0 + 80.0, 25.0 + 25.0 + 80.0]
    );
    let r = (25.0f64 * 25.0 + 50.0 * 50.0 + 25.0 * 25.0).sqrt();
    assert_eq!(turned[0], (r + 25.0) * 3f64.sqrt() + 80.0);
    assert_eq!(allowed, 80.0 - 18.001 - 1.0);
    let c = fio_physics::Reach {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        room: 10.0,
    };
    assert!(c.holds(10.0, -10.0, 0.0) && !c.holds(10.0001, 0.0, 0.0));
}

/// A splinter: sharp towards the player's way (z = 0), its edge upright and
/// `away` from it. Its two sides, each moved out by the player's radius,
/// meet on the way.
fn splinter(away: f64) -> Map {
    let (s, c) = 5f64.to_radians().sin_cos();
    let plane = |n: [f64; 3], d: f64| {
        let mut m = Map::new();
        m.insert("n", Value::Array(n.map(Value::Float).to_vec()));
        m.insert("d", Value::Float(d));
        Value::Object(m)
    };
    // (Its edge 20 before its middle: n . edge is s * 20 for both sides.)
    let sides = [
        plane([c, 0.0, -s], s * 20.0),
        plane([-c, 0.0, -s], s * 20.0),
        plane([0.0, 0.0, 1.0], 20.0),
        plane([0.0, 1.0, 0.0], 60.0),
        plane([0.0, -1.0, 0.0], 60.0),
    ];
    let mut shape = Map::new();
    shape.insert("planes", Value::Array(sides.to_vec()));
    let size = [80.0 * s / c, 120.0, 40.0];
    let mut b = box_brush("splinter", [300.0, 60.0, away + 20.0], size, &[]);
    b.insert("geometry", Value::Object(shape));
    let mesh = fio_geometry::build_collision_mesh(&mut b, &Solve);
    assert!(mesh.is_some());
    b
}

/// The owner's map, 2026-12-25: a splinter of rock more than 100 units off
/// held the player where they stood, in the middle of an open floor, once a
/// prop with a mesh was near. (And pushed them, without one, from closer.)
#[test]
fn a_splinter_stops_nobody_who_does_not_touch_it() {
    // A small mesh prop on the other side of the way.
    let at = |x, y, z| [300.0 + x, y, -110.0 + z];
    let prop = vec![(
        [at(0.0, 0.0, 0.0), at(20.0, 0.0, 0.0), at(0.0, 40.0, 0.0)],
        [0.0, 0.0, 1.0],
    )];
    let prop = MeshProxy::new(scenery_handle(0), prop, 256.0).unwrap();
    let mut meshes = MeshWorld::default();
    meshes.proxies.push(prop);
    for (away, meshes) in [(100.0, Some(&meshes)), (45.0, Some(&meshes)), (45.0, None)] {
        let q = Q2::new(vec![q2_floor(0.0), splinter(away)]);
        let mut p = q.standing(0.0);
        let scene = Scene {
            world: &q.w,
            grid: None,
            moving: &fio_physics::Moving::new(&[], &[]),
            runtime: &Still,
            terrain: None,
            solver: &Solve,
            gravity: None,
            zero_g: false,
        };
        let ex = Extras {
            meshes,
            ..Default::default()
        };
        for _ in 0..180 {
            p.update_with(1.0 / 60.0, mv(0.0, 1.0), &scene, &ex);
        }
        assert!(p.pos.x > 500.0, "{away}: stopped at {}", p.pos.x);
        assert!(p.pos.z.abs() < 0.01, "{away}: pushed to {}", p.pos.z);
    }
}

/// A wall along the way's side that ends at `tip` in a sharp edge, cut to meet
/// another at a corner: its flat side looks back along the way, its end goes
/// back at 45 degrees.
fn cut_wall(tip: f64) -> Map {
    let plane = |n: [f64; 3], d: f64| {
        let mut m = Map::new();
        m.insert("n", Value::Array(n.map(Value::Float).to_vec()));
        m.insert("d", Value::Float(d));
        Value::Object(m)
    };
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let sides = [
        plane([-1.0, 0.0, 0.0], 8.0),
        plane([1.0, 0.0, 0.0], 8.0),
        plane([half, 0.0, half], half * (100.0 - 8.0)),
        plane([0.0, 0.0, -1.0], 100.0),
        plane([0.0, 1.0, 0.0], 60.0),
        plane([0.0, -1.0, 0.0], 60.0),
    ];
    let mut shape = Map::new();
    shape.insert("planes", Value::Array(sides.to_vec()));
    let mut b = box_brush(
        "cut wall",
        [300.0, 60.0, tip - 100.0],
        [16.0, 120.0, 200.0],
        &[],
    );
    b.insert("geometry", Value::Object(shape));
    assert!(fio_geometry::build_collision_mesh(&mut b, &Solve).is_some());
    b
}

/// DM_Space, 2027-01-01: who slid along a wall was held where the wall
/// beside it ended in a cut corner, though that only just touched them.
#[test]
fn a_cut_end_of_a_wall_does_not_hold_who_slides_past_it() {
    // (The edge is level with the player's side, 25 from their middle.)
    let wall = box_brush("along", [300.0, 60.0, 33.0], [1000.0, 120.0, 16.0], &[]);
    let q = Q2::new(vec![q2_floor(0.0), cut_wall(-25.0), wall]);
    let mut p = q.standing(0.0);
    for _ in 0..180 {
        q.frames(&mut p, 1, mv(0.0, 1.0));
    }
    assert!(p.pos.x > 500.0, "stopped at {}", p.pos.x);
    // And one that is in the way still stops them.
    let q = Q2::new(vec![q2_floor(0.0), cut_wall(0.0)]);
    let mut p = q.standing(0.0);
    for _ in 0..30 {
        q.frames(&mut p, 1, mv(0.0, 1.0));
    }
    assert!(p.pos.x < 292.0, "went into it: {}", p.pos.x);
}

/// Who walks at a pointed pillar a little off its point slides round it.
#[test]
fn a_pointed_pillar_lets_who_hits_it_off_its_point_slide_round() {
    let plane = |n: [f64; 3], d: f64| {
        let mut m = Map::new();
        m.insert("n", Value::Array(n.map(Value::Float).to_vec()));
        m.insert("d", Value::Float(d));
        Value::Object(m)
    };
    // (Its point looks back along the way: 60 degrees.)
    let (sin, cos) = (0.5, 0.75f64.sqrt());
    let sides = [
        plane([-sin, 0.0, cos], sin * 60.0),
        plane([-sin, 0.0, -cos], sin * 60.0),
        plane([1.0, 0.0, 0.0], 60.0),
        plane([0.0, 1.0, 0.0], 60.0),
        plane([0.0, -1.0, 0.0], 60.0),
    ];
    for off in [3.0, 10.0, 20.0] {
        let mut shape = Map::new();
        shape.insert("planes", Value::Array(sides.to_vec()));
        let mut b = box_brush("point", [200.0, 60.0, -off], [120.0, 120.0, 160.0], &[]);
        b.insert("geometry", Value::Object(shape));
        assert!(fio_geometry::build_collision_mesh(&mut b, &Solve).is_some());
        let q = Q2::new(vec![q2_floor(0.0), b]);
        let mut p = q.standing(0.0);
        for _ in 0..180 {
            q.frames(&mut p, 1, mv(0.0, 1.0));
        }
        assert!(
            p.pos.x > 300.0,
            "{off} off the point: stopped at {}",
            p.pos.x
        );
    }
}
