//! Monster arenas: a sealed room with several teams of awake monsters that
//! fight until one team is left (`tests/diff/maps/Monster_Arena_*.json`, written
//! by `diff/python/make_monster_arena.py`). The player starts in a closed
//! box beside the arena, out of sight and reach.
//!
//! * `teams_fight_until_one_is_left`: the 4 x 12 arena. Every team takes
//!   damage and loses monsters, the fight ends with one team standing, and
//!   nobody touches the player.
//! * `a_big_battle_is_the_same_on_any_number_of_threads`: 8 x 64 monsters,
//!   on one thread and on four: every record, position and health
//!   bit-identical at every checkpoint.
//! * The 4 x 12 arena is also a trace fixture (`tests/diff/fixtures/trace`),
//!   emitted by Python Fio: `trace.rs` holds Rust to it tick by tick.
//! * `arena_cost` (ignored; `--ignored --nocapture`): the AI step's cost per
//!   arena, one thread and all cores.

use fio_diff::{load_world, workspace_root};
use fio_json::{Map, Value};
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use fio_world::World;
use std::collections::BTreeMap;
use std::time::Instant;

fn arena(name: &str) -> World {
    load_world(&workspace_root().join(format!("tests/diff/maps/Monster_Arena_{name}.json"))).unwrap()
}

/// The player stands still in their box.
fn idle() -> TickInput {
    TickInput::default()
}

/// Per team: (monsters alive, total health of the living).
fn teams(w: &World) -> BTreeMap<String, (usize, f64)> {
    let mut out = BTreeMap::new();
    for r in 0..w.things.len() {
        if &*w.things.kind[r] != "monster" {
            continue;
        }
        let p = &w.things.props[r];
        let team = p.get("team").and_then(Value::as_str).unwrap_or("").to_string();
        let e = out.entry(team).or_insert((0usize, 0.0f64));
        let dead = p.get("dead").is_some_and(Value::truthy);
        if !dead {
            e.0 += 1;
            e.1 += p.get("health").and_then(Value::as_f64).unwrap_or(0.0);
        }
    }
    out
}

struct Run {
    /// `teams` every 60 ticks (one second of game time), from tick 0.
    seconds: Vec<BTreeMap<String, (usize, f64)>>,
    player_health: Vec<f64>,
    records: Vec<Map>,
    pos: Vec<[u64; 3]>,
    ticks: u64,
}

/// Play `name` for at most `max_ticks`, stopping early once one team is
/// left (when `until_won`).
fn play(name: &str, max_ticks: u64, until_won: bool) -> Run {
    let mut w = arena(name);
    let mut s = PlaySession::start(&mut w).expect("the arena has a PlayerStart");
    let mut run = Run { seconds: vec![teams(&w)], player_health: vec![s.player_health()], records: vec![], pos: vec![], ticks: 0 };
    for i in 1..=max_ticks {
        s.step(&mut w, &idle());
        s.step_monster_ai(&mut w);
        run.ticks = i;
        if i % 60 == 0 {
            let t = teams(&w);
            let standing = t.values().filter(|(alive, _)| *alive > 0).count();
            run.seconds.push(t);
            run.player_health.push(s.player_health());
            if until_won && standing <= 1 {
                break;
            }
        }
    }
    run.records = w.things.props.clone();
    run.pos = w.things.pos.iter().map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]).collect();
    run
}

fn show(run: &Run) -> String {
    let mut out = String::new();
    for (k, t) in run.seconds.iter().enumerate() {
        let cells: Vec<String> = t.iter().map(|(team, (alive, hp))| format!("{team} {alive:>3} ({hp:>5})")).collect();
        out += &format!("{k:>3}s  {}  player {}\n", cells.join("  "), run.player_health[k]);
    }
    out
}

#[test]
fn teams_fight_until_one_is_left() {
    let run = play("4x12", 60 * 120, true);
    let report = show(&run);
    eprintln!("{report}");
    let first = &run.seconds[0];
    let last = run.seconds.last().unwrap();
    assert_eq!(first.len(), 4, "four teams");
    assert!(first.values().all(|&(alive, hp)| alive == 12 && hp == 480.0), "{report}");
    // Every team was hurt, and every team but the winner was wiped out.
    for (team, &(_, hp0)) in first {
        assert!(last[team].1 < hp0, "{team} took no damage\n{report}");
    }
    let standing: Vec<_> = last.iter().filter(|(_, (alive, _))| *alive > 0).collect();
    assert_eq!(standing.len(), 1, "one team left\n{report}");
    // Losses happened over time, not at once: the living count falls in
    // steps across several seconds.
    let totals: Vec<usize> = run.seconds.iter().map(|t| t.values().map(|v| v.0).sum()).collect();
    assert!(totals.windows(2).all(|w| w[1] <= w[0]), "nobody comes back\n{report}");
    assert!(totals.windows(2).filter(|w| w[1] < w[0]).count() >= 3, "{report}");
    // The player, sealed off, is never touched.
    assert!(run.player_health.iter().all(|&h| h == run.player_health[0]), "{report}");
}

#[test]
fn a_big_battle_is_the_same_on_any_number_of_threads() {
    let one = fio_par::with_threads(1, || play("8x64", 600, false));
    let four = fio_par::with_threads(4, || play("8x64", 600, false));
    // The battle is under way: monsters have died.
    let start: usize = one.seconds[0].values().map(|v| v.0).sum();
    let end: usize = one.seconds.last().unwrap().values().map(|v| v.0).sum();
    assert!(end < start, "a fight happened\n{}", show(&one));
    for (k, (a, b)) in one.seconds.iter().zip(&four.seconds).enumerate() {
        assert_eq!(a.len(), b.len());
        for (team, x) in a {
            let y = b[team];
            assert_eq!((x.0, x.1.to_bits()), (y.0, y.1.to_bits()), "second {k}, team {team}");
        }
    }
    assert_eq!(one.records, four.records);
    assert_eq!(one.pos, four.pos);
}

/// The AI step's mean cost per arena, best of three, on one thread and on
/// every core.
#[test]
#[ignore]
fn arena_cost() {
    println!("{:>8} {:>9} {:>12} {:>12} {:>8}  (AI ms per AI tick, 300 ticks; {} threads)", "arena", "monsters", "1 thread", "all", "speedup", fio_par::threads());
    for name in ["4x12", "4x64", "8x64", "8x128"] {
        let mut cost = [f64::INFINITY; 2];
        let mut count = 0;
        for _ in 0..3 {
            for (k, threads) in [1usize, fio_par::threads()].into_iter().enumerate() {
                let mean = fio_par::with_threads(threads, || {
                    let mut w = arena(name);
                    count = (0..w.things.len()).filter(|&r| &*w.things.kind[r] == "monster").count();
                    let mut s = PlaySession::start(&mut w).unwrap();
                    let (mut total, mut steps) = (0.0, 0);
                    for i in 1..=300u64 {
                        s.step(&mut w, &idle());
                        let t = Instant::now();
                        s.step_monster_ai(&mut w);
                        if i % 2 == 1 {
                            total += t.elapsed().as_secs_f64() * 1000.0;
                            steps += 1;
                        }
                    }
                    total / steps as f64
                });
                cost[k] = cost[k].min(mean);
            }
        }
        println!("{:>8} {:>9} {:>12.3} {:>12.3} {:>7.2}x", name, count, cost[0], cost[1], cost[0] / cost[1]);
    }
}
