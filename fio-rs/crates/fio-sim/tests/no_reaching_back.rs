//! No reaching back (ARCHITECTURE): with nothing changing, what a stage of
//! the tick looks at does not grow with the map. Counted, not timed
//! (`fio_prof::tally`), over the same second of Play on a map and on one with
//! twice as much in it, all of what is added far from the player.
//!
//! `cargo test -p fio-sim --test no_reaching_back -- --nocapture` prints what
//! each stage looked at. A release build counts nothing: these tests do
//! nothing there.

use fio_prof::tally::{self, Looked};
use fio_sim::PlaySession;
use fio_world::World;

mod big_map;
use big_map::{big_world, office};

/// A stage that still looks at more on a larger map with nothing changing.
struct Stays {
    stage: &'static str,
    /// The most it may look at in the 60 ticks, rows, records and lookups
    /// together, on the larger of each pair of maps: Big World, the office.
    most: [u64; 2],
    /// What it goes over, where, and why that is still so.
    why: &'static str,
}

/// They can only shrink: one that looks at more than its limit fails the
/// test, and so does one listed here that no longer grows.
const STAYS: &[Stays] = &[
    Stays {
        stage: "movers, doors, groups",
        most: [2400, 0],
        why: "every group's leader and door (agent/sweep-world)",
    },
    Stays {
        stage: "carried lights, paths, rotations",
        most: [33600, 4920],
        why: "every parented light, decal and Rotate, its record opened (agent/sweep-world)",
    },
    Stays {
        stage: "io, gravity volumes, timers, fades",
        most: [4800, 3501],
        why: "every logic timer's record (agent/sweep-world); every gravity volume, not counted yet",
    },
    Stays {
        stage: "player",
        most: [8220, 55740],
        why: "every mover's row looked up by handle, each move (fio-physics Player::update_in, collider_of)",
    },
    Stays {
        stage: "gui aim, use key",
        most: [2640, 16320],
        why: "every GUI carrier's record (gui_runtime.rs)",
    },
    Stays {
        stage: "pickups",
        most: [21480, 4500],
        why: "every monster that takes pickups, parked ones too (monsters.rs, agent/sweep-ai)",
    },
    Stays {
        stage: "monsters: left behind",
        most: [19200, 0],
        why: "every monster that drops things (monsters.rs, agent/sweep-ai)",
    },
    Stays {
        stage: "triggers",
        most: [160, 984],
        why: "every trigger's time to its next poll, a dense row each, ten times a second (trigger_table.rs, Table::advance); not timed against a queue yet",
    },
    Stays {
        stage: "monster ai",
        most: [96750, 0],
        why: "every monster's handle, flags and revision (fio-ai pace.rs, agent/sweep-ai)",
    },
];

/// What each stage looks at in a second of a player standing still, once all
/// has come to rest.
fn looked_at(mut w: World) -> Vec<(&'static str, Looked)> {
    fio_par::with_threads(1, || {
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..600 {
            s.tick_on(&mut w);
        }
        tally::begin();
        for _ in 0..60 {
            s.tick_on(&mut w);
        }
        let seen = tally::take();
        s.stop(&mut w);
        seen
    })
}

/// A stage that looked at more on the larger map.
struct Grew {
    stage: &'static str,
    map: usize,
    /// What it looked at there, in all.
    total: u64,
    line: String,
}

/// The stages that look at more in `large` than in `small`.
fn growing(name: &str, map: usize, [small, large]: [Vec<(&'static str, Looked)>; 2]) -> Vec<Grew> {
    println!("{name}: rows / records / lookups in 60 ticks, on the map and with twice as much");
    let show = |l: &Looked| format!("{}/{}/{}", l.rows, l.records, l.lookups);
    let mut out = Vec::new();
    for (stage, more) in &large {
        let found = small.iter().find(|s| s.0 == *stage);
        let few = found.map_or(Looked::default(), |s| s.1);
        println!("  {stage:<36} {:>22} {:>22}", show(&few), show(more));
        let grows = [
            (few.rows, more.rows),
            (few.records, more.records),
            (few.lookups, more.lookups),
        ];
        if grows.iter().any(|(few, more)| more > few) {
            let line = format!("{name}: {stage}: {} -> {}", show(&few), show(more));
            let total = more.total();
            out.push(Grew {
                stage,
                map,
                total,
                line,
            });
        }
    }
    out
}

#[test]
fn at_rest_no_stage_looks_at_more_on_a_larger_map() {
    if !cfg!(debug_assertions) {
        return;
    }
    // (Each on a thread, and with a worker, of its own.)
    let [big, bigger, office_, offices] = std::thread::scope(|s| {
        [
            s.spawn(|| looked_at(big_world(5))),
            s.spawn(|| looked_at(big_world(10))),
            s.spawn(|| looked_at(office(0))),
            s.spawn(|| looked_at(office(1))),
        ]
        .map(|t| t.join().unwrap())
    });
    let mut found = growing("Big World", 0, [big, bigger]);
    found.extend(growing("Office_1970s", 1, [office_, offices]));
    let listed = |stage: &str| STAYS.iter().find(|s| s.stage == stage);
    let mut wrong = Vec::new();
    for f in &found {
        match listed(f.stage) {
            Some(s) if f.total <= s.most[f.map] => {}
            Some(s) => wrong.push(format!("{} (at most {}: {})", f.line, s.most[f.map], s.why)),
            None => wrong.push(f.line.clone()),
        }
    }
    assert!(wrong.is_empty(), "these reach back:\n{}", wrong.join("\n"));
    for s in STAYS {
        assert!(
            found.iter().any(|f| f.stage == s.stage),
            "{} is mended: take it out of STAYS",
            s.stage
        );
    }
}

/// The stages that look at more on a larger map when a thing comes or goes:
/// the most in 60 such ticks on the larger of the two (32 portals, 16
/// Effects, 640 monsters), and why. They can only shrink, as [`STAYS`].
const PASSING_STAYS: &[(&str, i64, &str)] = &[
    (
        "player",
        17340,
        "every portal's row, read afresh so that what the tick knows of the bodies by them starts again as it did (portals.rs, rebuild_links)",
    ),
    (
        "effects",
        8490,
        "every Effect's row takes its place and lifetime from the record, as Python's reconcile does (explosions/effects.rs, project)",
    ),
    (
        "pickups",
        90300,
        "the monsters that take pickups are listed again (monsters.rs, agent/sweep-ai)",
    ),
    (
        "monsters: left behind",
        40320,
        "the monsters that drop things are listed again (monsters.rs, agent/sweep-ai)",
    ),
];

/// What a second of ticks looks at, one in which nothing comes or goes, one
/// in whose every tick `kind` comes, and one in whose every tick it goes.
fn looked_at_passing(mut w: World, kind: &str) -> [Vec<(&'static str, Looked)>; 3] {
    fio_par::with_threads(1, || {
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..600 {
            s.tick_on(&mut w);
        }
        let first = w.things.of_kind(fio_world::Kind::of(kind)).next().unwrap();
        let first = w.things.handle(first);
        let had = w.things.len();
        let seen = [0, 1, 2].map(|what| {
            tally::begin();
            for _ in 0..60 {
                // (The console's own work is not the tick's.)
                tally::aside(|| match what {
                    1 => _ = s.clone_thing(&mut w, first, 16.0),
                    2 => {
                        let last = w.things.handle(w.things.len() - 1);
                        s.remove_session_things(&mut w, &[last]);
                    }
                    _ => {}
                });
                s.tick_on(&mut w);
            }
            tally::take()
        });
        assert_eq!(w.things.len(), had);
        s.stop(&mut w);
        seen
    })
}

/// A thing that comes or goes costs a tick no more on a larger map: what the
/// tick looks at beyond what it does at rest is the same.
#[test]
fn a_thing_that_comes_or_goes_costs_no_more_on_a_larger_map() {
    if !cfg!(debug_assertions) {
        return;
    }
    let kinds = ["light", "effect"];
    let runs = std::thread::scope(|s| {
        let of = |far, kind| s.spawn(move || looked_at_passing(big_world(far), kind));
        kinds
            .map(|kind| [of(2, kind), of(4, kind)])
            .map(|pair| pair.map(|t| t.join().unwrap()))
    });
    let mut wrong = Vec::new();
    let mut grew = Vec::new();
    for (kind, runs) in kinds.iter().zip(&runs) {
        for (what, name) in [(1, "comes"), (2, "goes")] {
            println!("a {kind} {name}: looked at beyond a tick at rest, 60 ticks");
            let more = |run: &[Vec<(&'static str, Looked)>; 3], stage: &str| {
                let of = |seen: &[(&'static str, Looked)]| {
                    let found = seen.iter().find(|s| s.0 == stage);
                    found.map_or(0, |s| s.1.total()) as i64
                };
                of(&run[what]) - of(&run[0])
            };
            for (stage, _) in &runs[1][what] {
                let [small, large] = [0, 1].map(|i| more(&runs[i], stage));
                if small != 0 || large != 0 {
                    println!("  {stage:<36} {small:>8} {large:>8}");
                }
                if large > small {
                    grew.push(*stage);
                }
                let known = PASSING_STAYS.iter().find(|s| s.0 == *stage);
                if large > small && known.is_none_or(|s| large > s.1) {
                    wrong.push(format!("a {kind} {name}: {stage}: {small} -> {large}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "these reach back:\n{}", wrong.join("\n"));
    for (stage, _, _) in PASSING_STAYS {
        assert!(
            grew.contains(stage),
            "{stage} is mended: take it out of PASSING_STAYS"
        );
    }
}
