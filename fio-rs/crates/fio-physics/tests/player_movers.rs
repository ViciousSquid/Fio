//! A player among many movers meets those near it, found by the grid's cells,
//! and moves as it would were every one gathered. (A debug build plays each
//! tick both ways and compares, in `Player::update_with`; so do `box_fits`
//! and `hull_fits`. These runs put it to the test.)

mod common;

use common::*;
use fio_geometry::placement::Runtime;
use fio_geometry::Solve;
use fio_json::Value;
use fio_physics::gravity_frame::{frame_for, hull_fits};
use fio_physics::{Extras, MoveInput, Moving, Player, RuntimeTable, Scene, SpatialGrid};

const DT: f64 = 1.0 / 60.0;

/// A small generator, the same everywhere.
struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn within(&mut self, r: f64) -> f64 {
        (self.roll() * 2.0 - 1.0) * r
    }
}

/// Plays `ticks` among 300 movers and doors in a cube of half `room`.
/// Returns how many ticks ended standing on one.
fn play(seed: u64, down: Option<[f64; 3]>, wet: bool, speed: f64, ticks: usize) -> usize {
    let mut dice = Dice(seed);
    let room = 700.0;
    let mut brushes = vec![box_brush(
        "floor",
        [0.0, -740.0, 0.0],
        [4000.0, 40.0, 4000.0],
        &[],
    )];
    if wet {
        brushes.push(box_brush(
            "pool",
            [0.0, -400.0, 0.0],
            [4000.0, 640.0, 4000.0],
            &[("is_water", t())],
        ));
    }
    for i in 0..300 {
        let at = [dice.within(room), dice.within(room), dice.within(room)];
        let size = [
            40.0 + dice.roll() * 160.0,
            10.0 + dice.roll() * 60.0,
            40.0 + dice.roll() * 160.0,
        ];
        let kind = if i % 3 == 0 { "is_door" } else { "is_mover" };
        let mut more = vec![(kind, t()), ("distance", Value::Float(64.0))];
        if i % 7 == 0 {
            // Both: it is in the list once.
            more.push(("is_mover", t()));
        }
        brushes.push(box_brush(&format!("m{i}"), at, size, &more));
    }
    let mut w = world_of(brushes);
    let flagged = |key: &str| -> Vec<_> {
        let store = &w.brushes;
        let rows =
            (0..store.len()).filter(|&r| store.records[r].get(key).is_some_and(Value::truthy));
        rows.map(|r| store.handle(r)).collect()
    };
    let (movers, doors) = (flagged("is_mover"), flagged("is_door"));
    let moving = Moving::new(&movers, &doors);
    assert_eq!(moving.list().len(), 300);
    let centre = |h| {
        let at = w
            .brushes
            .record(h)
            .unwrap()
            .get("pos")
            .and_then(Value::as_vec3)
            .unwrap();
        [at[0], at[1], at[2]]
    };
    let homes: Vec<_> = moving.list().iter().map(|&h| (h, centre(h))).collect();
    let mut rt = RuntimeTable::default();
    let mut grid = SpatialGrid::new();
    grid.populate(&mut w, &rt, &Solve);
    let mut p = Player::new(0.0, 0.0, 0.0, true);
    p.speed_scale = speed;
    let frame = down.and_then(frame_for);
    let mut stood = 0;
    for tick in 0..ticks {
        for (i, &(h, at)) in homes.iter().enumerate().skip(tick % 5).step_by(5) {
            // Some go far beyond the travel they are filed for.
            let far = if i % 11 == 0 { 600.0 } else { 60.0 };
            let by = fio_math::det::sin((tick + i) as f64 / 20.0) * far;
            let to = [at[0], at[1] + by, at[2] + by * 0.5];
            // One in four turns: met as a shape, and pushes sideways.
            rt.set(
                h,
                if i % 4 == 0 {
                    Runtime::spun(to, [0.6, 0.0, 0.8], by * 0.02)
                } else {
                    Runtime::moved(to)
                },
            );
        }
        grid.sync(&mut w, &rt, &Solve);
        if tick % 90 == 0 {
            // Elsewhere, and now and then flung faster than the cover holds.
            p.pos = fio_math::Vec3::new(
                dice.within(600.0) as f32,
                dice.within(600.0) as f32,
                dice.within(600.0) as f32,
            );
            let fling = if tick % 180 == 0 { 9000.0 } else { 300.0 };
            p.velocity =
                fio_math::Vec3::new(dice.within(fling) as f32, 0.0, dice.within(fling) as f32);
        }
        p.angle += dice.within(0.2);
        let input = MoveInput {
            x: dice.within(1.0) as f32,
            z: 1.0,
            jump: dice.roll() < 0.5,
            crouch: dice.roll() < 0.2,
            sprint: dice.roll() < 0.5,
        };
        let scene = Scene {
            world: &w,
            grid: Some(&grid),
            moving: &moving,
            runtime: &rt,
            terrain: None,
            solver: &Solve,
            gravity: None,
            zero_g: false,
        };
        let ex = Extras {
            frame,
            ..Default::default()
        };
        p.update_with(DT, input, &scene, &ex);
        stood += p.ground_object.is_some_and(
            |g| matches!(g, fio_physics::player::Ground::Brush(h) if moving.place(h).is_some()),
        ) as usize;
        let c = [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64];
        hull_fits(&p, frame.as_ref(), c, &scene);
        Player::box_fits(&scene, &ex, c.map(|v| v - 40.0), c.map(|v| v + 40.0));
    }
    stood
}

#[test]
fn as_with_every_mover() {
    assert!(play(0x5eed, None, false, 1.0, 1500) > 50);
}

#[test]
fn as_with_every_mover_faster() {
    assert!(play(0xfa57, None, false, 8.0, 1500) > 10);
}

#[test]
fn as_with_every_mover_out_of_the_water() {
    play(0x3a7e, None, true, 1.0, 1500);
}

#[test]
fn as_with_every_mover_in_a_turned_frame() {
    for (i, down) in [
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
    ]
    .into_iter()
    .enumerate()
    {
        assert!(play(77 + i as u64, Some(down), false, 1.0, 500) > 5);
    }
}
