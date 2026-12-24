//! The standing table, the crowd and who rests, against going over everybody.

use fio_json::Value;
use fio_math::{DVec3, Vec3};
use fio_physics::SpatialGrid;
use fio_world::spatial::{NO_TIER, TIER_DORMANT};
use fio_world::store::Parked;
use fio_world::World;

use crate::constants::MONSTER_SIGHT_RANGE;
use crate::host::{PlayerView, RecordingHost};
use crate::props::{hostile, side, truthy, Whom};
use crate::{Cx, MonsterAi};

struct Dice(u64);
impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    /// A place in a square, on a grid coarse enough for ties.
    fn place(&mut self) -> DVec3 {
        let mut at = || self.below(60) as f64 * 40.0 - 1200.0;
        DVec3::new(at(), at() / 8.0, at())
    }
}

fn world(monsters: usize, props: &str) -> World {
    let one = |i: usize| {
        let (x, z) = ((i % 64) as f64 * 40.0, (i / 64) as f64 * 40.0);
        format!(
            r#"{{"type":"monster","pos":[{x},0,{z}],"properties":{{"id":"m{i}"{}{props}}}}}"#,
            if props.is_empty() { "" } else { "," }
        )
    };
    let all: Vec<String> = (0..monsters).map(one).collect();
    let level = format!(r#"{{"brushes":[],"things":[{}]}}"#, all.join(","));
    World::from_level(&fio_json::parse(&level).unwrap()).unwrap()
}

fn cx<'a>(
    world: &'a mut World,
    grid: &'a SpatialGrid,
    host: &'a mut RecordingHost,
    at: [f32; 3],
) -> Cx<'a> {
    Cx {
        world,
        grid,
        host,
        player: PlayerView {
            id: 1,
            pos: Vec3::from_array(at),
            camera_height: 48.0,
            notarget: false,
            dead: false,
            up: None,
        },
        players: Vec::new(),
        gravity: -800.0,
    }
}

const STEP: f64 = 1.0 / 30.0;

/// Records read and rows gone over in `steps` steps in which nothing happens
/// but that a player far away walks, after a second to settle.
fn looked_at(ai: &mut MonsterAi, world: &mut World, steps: usize) -> (u64, u64) {
    let (grid, mut host) = (SpatialGrid::new(), RecordingHost::new());
    let mut run = |ai: &mut MonsterAi, steps: usize| {
        for i in 0..steps {
            let at = [-40_000.0 + i as f32 * 5.0, 0.0, 0.0];
            ai.update(&mut cx(world, &grid, &mut host, at), STEP);
        }
        (ai.roll.records_read, ai.roll.rows_looked_at)
    };
    let before = run(ai, 30);
    let after = run(ai, steps);
    (after.0 - before.0, after.1 - before.1)
}

#[test]
fn monsters_with_nothing_to_do_are_not_looked_at_however_many() {
    let kinds = [
        ("asleep", r#""awake":false"#),
        ("asleep in teams", r#""awake":false,"team":"red""#),
        ("listening", r#""awake":false,"can_hear":true"#),
        ("dead", r#""awake":true,"dead":true"#),
        ("waiting", r#""awake":false,"triggered":true"#),
        ("off", r#""awake":true,"disabled":true"#),
        ("hidden", r#""awake":true,"hidden":true,"is_shooting":true"#),
    ];
    for (name, props) in kinds {
        for n in [10, 3000] {
            let looked = looked_at(&mut MonsterAi::new(), &mut world(n, props), 60);
            assert_eq!(looked, (0, 0), "{n} {name}");
        }
    }
    // Parked ones, awake as they are.
    for n in [10, 3000] {
        let mut world = world(n, r#""awake":true"#);
        world.park_things(0..n, Parked::Thing);
        (0..n).for_each(|r| world.set_tier(r, TIER_DORMANT));
        let looked = looked_at(&mut MonsterAi::new(), &mut world, 60);
        assert_eq!(looked, (0, 0), "{n} parked");
    }
}

#[test]
fn a_change_costs_what_changed() {
    let mut looked = [10, 3000].map(|n| {
        let mut world = world(n, r#""awake":false"#);
        let mut ai = MonsterAi::new();
        looked_at(&mut ai, &mut world, 1);
        let h = world.things.handle(3);
        let (records, rows) = (ai.roll.records_read, ai.roll.rows_looked_at);
        world.set_thing_property(h, "note", Value::Int(1));
        world.set_thing_pos(h, DVec3::new(7.0, 0.0, 7.0));
        looked_at(&mut ai, &mut world, 5);
        (
            ai.roll.records_read - records,
            ai.roll.rows_looked_at - rows,
        )
    });
    assert_eq!(looked[0].0, 1, "one record, once");
    assert!(looked[0].1 < 6, "{looked:?}");
    looked.reverse();
    assert_eq!(looked[0], looked[1], "however many there are");
}

#[test]
fn every_question_is_answered_as_by_going_over_all_of_them() {
    const N: usize = 90;
    let mut dice = Dice(0x51ed_270b);
    let mut world = world(N, "");
    let mut ai = MonsterAi::new();
    let grid = SpatialGrid::new();
    let mut host = RecordingHost::new();
    let teams = ["", "red", "blue", "player"];
    for turn in 0..6000 {
        for _ in 0..dice.below(4) {
            let r = dice.below(N as u64) as usize;
            let h = world.things.handle(r);
            let yes = Value::Bool(dice.below(3) == 0);
            match dice.below(9) {
                0 | 1 => {
                    world.set_thing_pos(h, dice.place());
                }
                2 => {
                    let team = teams[dice.below(4) as usize];
                    world.set_thing_property(h, "team", Value::Str(team.into()));
                }
                3 => {
                    let dormant = dice.below(2) == 0;
                    let how = if dormant { Parked::Thing } else { Parked::No };
                    world.park_things([r], how);
                    world.set_tier(r, if dormant { TIER_DORMANT } else { NO_TIER });
                }
                k => {
                    let key = ["dead", "hidden", "awake", "non_hostile", "disabled"];
                    world.set_thing_property(h, key[k as usize - 4], yes);
                }
            }
        }
        if turn % 3 == 0 {
            ai.refresh(&mut world);
            ai.gather(&mut world);
        } else {
            ai.sync(&mut world);
            // (Between two gathers the table has them where it had.)
            let r = dice.below(N as u64) as usize;
            ai.table.put(r, dice.place().to_array());
            world.set_thing_pos(world.things.handle(r), dice.place());
            ai.sync(&mut world);
        }
        let row = dice.below(N as u64) as usize;
        let range = [MONSTER_SIGHT_RANGE, 150.0][turn % 2];
        let t = &ai.table;

        // The nearest enemy, by the table and by the World.
        let far = |a: [f64; 3], b: [f64; 3]| {
            let d: Vec<f32> = (0..3).map(|k| a[k] as f32 - b[k] as f32).collect();
            (d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]
        };
        let least = |rows: Vec<(f32, usize)>| {
            let within = |r: &&(f32, usize)| r.0 <= range as f32 * range as f32;
            let of = rows.iter().filter(within);
            of.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .map(|r| r.1)
        };
        let foe = |r: usize| {
            let whom = Whom::Monster {
                side: crate::roll::side(t.side[r]),
                non_hostile: t.non_hostile[r],
            };
            !(t.dead[r] || t.hidden[r] || t.parked[r])
                && hostile(crate::roll::side(t.side[row]), whom)
        };
        let all = (0..N).filter(|&r| foe(r));
        let want = least(all.map(|r| (far(t.pos[row], t.pos[r]), r)).collect());
        assert_eq!(ai.nearest_of(row, range), want, "turn {turn}, by the table");

        let things = &world.things;
        let parked = |r: usize| things.tier_of(r) >= TIER_DORMANT;
        let p = |r: usize| &things.props[r];
        let there = |r: usize| !(truthy(p(r), "dead") || things.hidden(r) || parked(r));
        let foe = |r: usize| {
            let whom = Whom::Monster {
                side: side(p(r)),
                non_hostile: truthy(p(r), "non_hostile"),
            };
            r != row && there(r) && hostile(side(p(row)), whom)
        };
        let at = |r: usize| things.pos[r].to_array();
        let all = (0..N).filter(|&r| foe(r));
        let want = least(all.map(|r| (far(at(row), at(r)), r)).collect());
        assert_eq!(ai.nearest_now(&world, row, range), want, "turn {turn}, now");

        // Who a shot meets on its way.
        let (from, to) = (dice.place().to_array(), dice.place().to_array());
        let mut want: Option<(f64, usize)> = None;
        let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        for r in (0..N).filter(|&r| there(r) && !t.parked[r] && r != row && length >= 1.0) {
            if t.side[row] != 0 && t.side[row] == t.side[r] {
                continue;
            }
            let u = d.map(|v| v / length);
            let c = t.pos[r];
            let rise = crate::constants::MONSTER_BODY_RISE * t.sprite_height[r];
            let oc = [from[0] - c[0], from[1] - (c[1] + rise), from[2] - c[2]];
            let b = 2.0 * (oc[0] * u[0] + oc[1] * u[1] + oc[2] * u[2]);
            let cc = (oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2]) - 80.0 * 80.0;
            let disc = b * b - 4.0 * cc;
            let at = (-b - disc.sqrt()) * 0.5;
            if disc >= 0.0 && at > 0.0 && at < length && want.is_none_or(|w| at < w.0) {
                want = Some((at, r));
            }
        }
        let hit = ai.crossfire(&mut world, row, from, to);
        assert_eq!(hit, want.map(|w| w.1), "turn {turn}, the shot");

        // Who is awake and near.
        let mut want = Vec::new();
        for r in 0..N {
            let (t, things) = (&ai.table, &world.things);
            let c = t.pos[r];
            let d = [c[0] - from[0], c[1] - from[1], c[2] - from[2]];
            let near = (d[0] * d[0] + d[1] * d[1]) + d[2] * d[2] <= range * range;
            let now = &things.props[r];
            let about = truthy(now, "awake") && !truthy(now, "dead") && !things.is_off(r);
            let parked = things.tier_of(r) >= TIER_DORMANT;
            if near && t.awake[r] && t.is_live(r) && about && !parked {
                want.push(r);
            }
        }
        let mut cx = cx(&mut world, &grid, &mut host, [0.0; 3]);
        assert_eq!(ai.who_is_near(&mut cx, from, range), want, "turn {turn}");

        // Whose bodies a shot may meet.
        let [lo, hi] = [f64::min, f64::max].map(|f| [f(from[0], to[0]), f(from[2], to[2])]);
        let found = ai.bodies_in(&mut world, lo, hi);
        let things = &world.things;
        for r in 0..N {
            let c = things.pos[r];
            let gone = truthy(&things.props[r], "dead")
                || things.hidden(r)
                || things.tier_of(r) >= TIER_DORMANT;
            let within = lo[0] <= c.x && c.x <= hi[0] && lo[1] <= c.z && c.z <= hi[1];
            let has = found.iter().any(|b| b.monster == things.handle(r));
            assert!(if gone { !has } else { has || !within }, "turn {turn}");
        }
        assert!(found
            .windows(2)
            .all(|w| { things.row(w[0].monster).unwrap() < things.row(w[1].monster).unwrap() }));
    }
}
