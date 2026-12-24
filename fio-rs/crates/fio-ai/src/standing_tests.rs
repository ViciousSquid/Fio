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

/// What 800 of a kind cost a step, standing about with the player far off:
/// `cargo test --release -p fio-ai --lib standing_cost -- --ignored --nocapture`
#[test]
#[ignore]
fn standing_cost() {
    let kinds = [
        ("asleep", r#""awake":false"#),
        ("dead", r#""awake":true,"dead":true"#),
        ("awake, nobody about", r#""awake":true,"can_hear":true"#),
        ("awake, one team", r#""awake":true,"team":"red""#),
        (
            "awake, on their own",
            r#""awake":true,"seeks_pickups":true"#,
        ),
    ];
    for (name, props) in kinds {
        let (mut ai, mut world) = (MonsterAi::new(), world(800, props));
        looked_at(&mut ai, &mut world, 1);
        let mut best = f64::INFINITY;
        for _ in 0..20 {
            let t = std::time::Instant::now();
            looked_at(&mut ai, &mut world, 70);
            best = best.min(t.elapsed().as_secs_f64() * 1e6 / 100.0);
        }
        println!("800 {name:<22} {best:>8.2} us a step");
    }
    for n in [10, 100, 800, 3000] {
        let (mut ai, mut world) = (MonsterAi::new(), world(n, r#""awake":false"#));
        let (grid, mut host) = (SpatialGrid::new(), RecordingHost::new());
        let mut best = f64::INFINITY;
        for i in 0..30 {
            let t = std::time::Instant::now();
            for k in 0..80 {
                let at = [-40_000.0 + (i * 80 + k) as f32 * 5.0, 0.0, 0.0];
                let mut cx = cx(&mut world, &grid, &mut host, at);
                let mut other = cx.player;
                (other.id, other.pos.z) = (2, 9000.0);
                cx.players = vec![cx.player, other];
                ai.update(&mut cx, STEP);
            }
            best = best.min(t.elapsed().as_secs_f64() * 1e6 / 80.0);
        }
        println!("{n:>4} asleep, two players      {best:>8.2} us a step");
    }
    let (mut ai, mut asleep) = (MonsterAi::new(), world(800, r#""awake":false"#));
    ai.refresh(&mut asleep);
    let rec = asleep.thing_record(0);
    let mut best = f64::INFINITY;
    for _ in 0..50 {
        asleep.add_thing_record(&rec);
        let t = std::time::Instant::now();
        ai.refresh(&mut asleep);
        best = best.min(t.elapsed().as_secs_f64() * 1e6);
    }
    println!("one more of 800: listed again {:.1} us", best);
    // What the parked cost: 100 awake, alone and among many that are parked.
    let row = crate::roll::Roll::bytes_a_row() + crate::table::MonsterTable::bytes_a_row();
    println!("a row, parked or not: {row} bytes and its words");
    for parked in [0, 800, 3000, 10_000] {
        let mut world = world(100 + parked, r#""awake":true"#);
        world.park_things(100..100 + parked, Parked::Thing);
        (100..100 + parked).for_each(|r| world.set_tier(r, TIER_DORMANT));
        let mut ai = MonsterAi::new();
        looked_at(&mut ai, &mut world, 1);
        let [mut step, mut listed] = [f64::INFINITY; 2];
        for _ in 0..20 {
            let t = std::time::Instant::now();
            looked_at(&mut ai, &mut world, 70);
            step = step.min(t.elapsed().as_secs_f64() * 1e6 / 100.0);
        }
        let rec = world.thing_record(0);
        for _ in 0..20 {
            world.add_thing_record(&rec);
            let t = std::time::Instant::now();
            ai.refresh(&mut world);
            listed = listed.min(t.elapsed().as_secs_f64() * 1e6);
        }
        println!("100 awake, {parked:>5} parked: {step:.2} us a step, listed again {listed:.0} us");
    }
}

/// Both ways to ask who is within 100 units of a place, by how many there are:
/// `cargo test --release -p fio-ai --lib near_cost -- --ignored --nocapture`
#[test]
#[ignore]
fn near_cost() {
    for n in [10, 40, 100, 800, 3000] {
        let (mut ai, mut world) = (MonsterAi::new(), world(n, ""));
        ai.refresh(&mut world);
        let mut dice = Dice(9);
        let places: Vec<DVec3> = (0..2000).map(|_| dice.place()).collect();
        let near = |a: DVec3, b: DVec3| (a - b).dot(a - b) < 1e4;
        let mut us = [f64::INFINITY; 2];
        for _ in 0..20 {
            let mut met = [0; 2];
            let t = std::time::Instant::now();
            for &at in &places {
                let things = &world.things;
                let there = |h: &fio_world::Handle| {
                    let r = things.row(*h);
                    r.is_some_and(|r| !things.hidden(r) && near(things.pos[r], at))
                };
                met[0] += ai.monsters().iter().filter(|h| there(h)).count();
            }
            us[0] = us[0].min(t.elapsed().as_secs_f64() * 1e6 / 2000.0);
            let t = std::time::Instant::now();
            for &at in &places {
                let (lo, hi) = ([at.x - 100.0, at.z - 100.0], [at.x + 100.0, at.z + 100.0]);
                let all = ai.bodies_in(&mut world, lo, hi);
                let pos = |b: &crate::roll::Body| DVec3::from_array(b.pos);
                met[1] += all.iter().filter(|b| near(pos(b), at)).count();
            }
            us[1] = us[1].min(t.elapsed().as_secs_f64() * 1e6 / 2000.0);
            assert_eq!(met[0], met[1]);
        }
        println!(
            "who is near, of {n:>4}: all of them {:.2} us, cells {:.2} us",
            us[0], us[1]
        );
    }
}

/// A host whose wires take monsters out of the map, and put others in, as
/// they are fired: in the midst of a step.
struct Reaper {
    dice: Dice,
    left: usize,
}

impl crate::host::MonsterHost for Reaper {
    fn player_health(&self) -> f64 {
        100.0
    }
    fn fire_output(&mut self, world: &mut World, source: fio_world::Handle, output: &str) {
        if output != "OnAttack" || self.left == 0 || world.things.row(source).is_none() {
            return;
        }
        self.left -= 1;
        let row = world.things.row(source).unwrap();
        let another = world.thing_record(row);
        let other = self.dice.below(world.things.len() as u64) as usize;
        let gone = if self.left % 3 == 0 {
            source
        } else {
            world.things.handle(other)
        };
        world.remove_thing(gone);
        if self.left % 2 == 0 {
            world.add_thing_record(&another);
        }
    }
}

#[test]
fn monsters_may_come_and_go_in_the_midst_of_a_step() {
    let mut world = world(120, r#""awake":true"#);
    for r in 0..120 {
        let team = Value::Str(["red", "blue"][r % 2].into());
        world.set_thing_property(world.things.handle(r), "team", team);
    }
    let mut ai = MonsterAi::new();
    let grid = SpatialGrid::new();
    let mut host = Reaper {
        dice: Dice(77),
        left: 90,
    };
    for _ in 0..400 {
        let mut cx = Cx {
            world: &mut world,
            grid: &grid,
            host: &mut host,
            player: PlayerView {
                id: 1,
                pos: Vec3::from_array([0.0; 3]),
                camera_height: 48.0,
                notarget: false,
                dead: false,
                up: None,
            },
            players: Vec::new(),
            gravity: -800.0,
        };
        ai.update(&mut cx, STEP);
    }
    assert_eq!(host.left, 0, "they came and went");
    ai.refresh(&mut world);
    assert_eq!(ai.monsters(), crate::host::monster_handles(&world));
}

/// Those ticked on their own open no record in a step but to write to it: what
/// they go by is in the roll and in the rows of the PathNodes.
#[test]
fn a_monster_ticked_on_its_own_opens_no_record() {
    use fio_prof::tally;
    let node = |i: usize| {
        format!(
            r#"{{"type":"PathNode","pos":[{},0,{}],"properties":{{"id":"n{i}","name":"N{i}","next_node":"N{}","radius":32}}}}"#,
            i % 2 * 40_000,
            i / 2 * 40_000,
            (i + 1) % 4
        )
    };
    let nodes: Vec<String> = (0..4).map(node).collect();
    for props in [
        r#""awake":true,"non_hostile":true,"patrol":true,"patrol_target":"N0""#,
        r#""awake":true,"non_hostile":true,"walk_to":"90000 0 90000""#,
        r#""awake":true,"limited_ammo":true,"ammo":3,"seeks_pickups":true,"takes_health":true"#,
        r#""awake":true,"uses_weapons":true,"inventory_enabled":true,"inventory":{"gun1":1}"#,
        r#""awake":true,"target_name":"N3""#,
    ] {
        for n in [10, 200] {
            let mut world = world(n, props);
            for node in &nodes {
                let rec = fio_json::parse(node).unwrap();
                world.add_thing_record(rec.as_object().unwrap());
            }
            let mut ai = MonsterAi::new();
            looked_at(&mut ai, &mut world, 30);
            let nodes_read = ai.nodes.reads;
            let written = |w: &World| w.things.revision.iter().map(|&r| u64::from(r)).sum::<u64>();
            let before = written(&world);
            tally::begin();
            let looked = looked_at(&mut ai, &mut world, 30);
            let seen = tally::take();
            assert!(looked.1 >= n as u64 * 30, "they are ticked");
            assert_eq!((looked.0, ai.nodes.reads - nodes_read), (0, 0), "{props}");
            if cfg!(debug_assertions) {
                // (To write one key opens a record so often.)
                let writes = 6 * (written(&world) - before);
                assert_eq!(seen[0].1.records, writes, "{n} {props}");
            }
        }
    }
}

/// Parked, and off the table's list for whoever asks who is on it.
fn park(world: &mut World, r: usize) {
    world.park_things([r], Parked::Thing);
    world.set_tier(r, TIER_DORMANT);
}

#[test]
fn a_parked_monster_is_no_longer_in_the_pass() {
    let mut world = world(4, r#""awake":true,"team":"red""#);
    let (grid, mut host, mut ai) = (SpatialGrid::new(), RecordingHost::new(), MonsterAi::new());
    let h: Vec<_> = (0..4).map(|r| world.things.handle(r)).collect();
    let step = |ai: &mut MonsterAi, world: &mut World, host: &mut RecordingHost, cheat| {
        let mut cx = cx(world, &grid, host, [100.0, 0.0, 900.0]);
        cx.player.notarget = cheat;
        ai.update(&mut cx, STEP);
    };
    step(&mut ai, &mut world, &mut host, false);
    // What a chase knows of one that is stuck is forgotten when it is parked.
    let rec = crate::state::StuckRec {
        ticks: 0,
        sidestep: 10,
        side: 0,
        dist: 500.0,
    };
    ai.chase_stuck.push((h[1], rec));
    ai.is_stuck.insert(h[1]);
    ai.turns_on(&mut world, h[0], h[1]);
    step(&mut ai, &mut world, &mut host, false);
    assert_eq!(ai.table.mode[0], crate::table::MODE_CHASE);
    assert!(ai.is_stuck.contains(&h[1]));
    park(&mut world, 1);
    // (Tidied up, which writes to it, and looked at once more.)
    (0..3).for_each(|_| step(&mut ai, &mut world, &mut host, false));
    assert!(!ai.is_stuck.contains(&h[1]) && ai.chase_stuck.iter().all(|e| e.0 != h[1]));
    // Who has turned on it is ticked on its own, as if it were gone.
    assert_eq!(ai.table.mode[0], crate::table::MODE_SCALAR);

    // With `notarget`, who asks first finds the table as it is, but for one
    // that others than now were in.
    world.set_thing_property(h[3], "team", Value::Str("blue".into()));
    step(&mut ai, &mut world, &mut host, true);
    let mut moved = |ai: &mut MonsterAi, world: &mut World, x: f64| {
        world.set_thing_pos(h[3], DVec3::new(x, 0.0, 0.0));
        ai.refresh(world);
        ai.pace.begin(STEP, false);
        ai.asked = false;
        let mut steps = Vec::new();
        ai.pace.choose(world, ai.roll.monsters(), &mut steps);
        let mut cx = cx(world, &grid, &mut host, [0.0; 3]);
        ai.find_closest_enemy(&mut cx, h[0], 1024.0);
        ai.table.pos[3][0]
    };
    assert_ne!(moved(&mut ai, &mut world, 300.0), 300.0, "as it was");
    park(&mut world, 2);
    moved(&mut ai, &mut world, 310.0);
    assert_eq!(moved(&mut ai, &mut world, 320.0), 320.0);
}

#[test]
fn a_sleeper_is_after_one_of_several_players_from_the_start() {
    let mut world = world(3, r#""awake":false"#);
    let (grid, mut host, mut ai) = (SpatialGrid::new(), RecordingHost::new(), MonsterAi::new());
    let mut step = |ai: &mut MonsterAi, at: [f32; 2], fair: bool| {
        let mut cx = cx(&mut world, &grid, &mut host, [at[0], 0.0, 0.0]);
        let mut other = cx.player;
        (other.id, other.pos.x, other.notarget) = (2, at[1], !fair);
        cx.players = vec![cx.player, other];
        ai.update(&mut cx, STEP);
    };
    let after = |ai: &MonsterAi| {
        ai.roll
            .monsters()
            .iter()
            .map(|&h| ai.quarry(h))
            .collect::<Vec<_>>()
    };
    step(&mut ai, [5000.0, 6000.0], true);
    assert_eq!(after(&ai), [Some(1); 3], "though both are far off");
    // The other has come nearer: each sees it at its own time to look about.
    let mut turned = Vec::new();
    for i in 0..8 {
        step(&mut ai, [5000.0, 3000.0], true);
        turned.extend(after(&ai).iter().filter(|q| **q == Some(2)).map(|_| i));
    }
    assert_eq!(after(&ai), [Some(2); 3]);
    assert!(turned.first() != turned.last(), "one after the other");
    // At once, when it is no longer to be had.
    step(&mut ai, [5000.0, 3000.0], false);
    assert_eq!(after(&ai), [Some(1); 3]);
}
