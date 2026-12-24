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

/// Stages that still look at more on a larger map with nothing changing, and
/// what is left to do in each. One that is mended must be taken out: a stage
/// listed here that no longer grows fails the test.
const NOT_YET: &[(&str, &str)] = &[
    (
        "movers, doors, groups",
        "every door's code against the last, every group's leader",
    ),
    (
        "carried lights, paths, rotations",
        "every parented light, path light and Rotate at rest",
    ),
    (
        "io, gravity volumes, timers, fades",
        "every logic timer's record; every gravity volume",
    ),
    ("texture lights", "every light that follows a picture"),
    (
        "gui aim, use key",
        "every door's reach; every GUI carrier (gui_runtime.rs)",
    ),
    ("pickups", "every Prop's handle (pickups.rs)"),
    ("physics", "every body's thing (props.rs)"),
    ("triggers", "every trigger's record (triggers.rs)"),
    ("portals", "every portal (portals.rs)"),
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

/// The stages that look at more in `large` than in `small`, and by how much.
fn growing(
    name: &str,
    [small, large]: [Vec<(&'static str, Looked)>; 2],
) -> Vec<(&'static str, String)> {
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
            out.push((*stage, line));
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
    let mut found = growing("Big World", [big, bigger]);
    found.extend(growing("Office_1970s", [office_, offices]));
    let listed = |stage: &str| NOT_YET.iter().any(|n| n.0 == stage);
    let new: Vec<&str> = found
        .iter()
        .filter(|f| !listed(f.0))
        .map(|f| &*f.1)
        .collect();
    assert!(new.is_empty(), "these reach back:\n{}", new.join("\n"));
    for (stage, _) in NOT_YET {
        assert!(
            found.iter().any(|f| f.0 == *stage),
            "{stage} is mended: take it out of NOT_YET"
        );
    }
}
