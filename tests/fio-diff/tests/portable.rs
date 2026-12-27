//! The simulation gives the same bits on every machine.
//!
//! Plays maps with Soma's bodies, monsters, movers, portals, gravity,
//! streaming and terrain, and compares the digest of the whole published
//! state (every tick) with `tests/diff/portable_digests.json`. CI runs this on
//! Linux, macOS and Windows, so a platform-dependent result anywhere in the
//! simulation (a libm call, a CPU-dispatched kernel, a core-count-dependent
//! split) fails it on some machine. See `fio_math::det`.
//!
//! After an intended change to the simulation, rewrite the file with
//! `FIO_DIFF_BLESS=1 cargo test -p fio-diff --test portable` and commit it.

use fio_diff::{check_digests, digest_of_play, workspace_root};

/// The maps, and for how many ticks each is played.
const MAPS: [(&str, u64); 13] = [
    ("maps/physics_test", 600),
    ("maps/gravity_test", 600),
    ("maps/Portal_Test", 600),
    ("maps/Office_1970s", 150),
    ("maps/Lift_1970s_Test", 600),
    ("maps/Terrain_Test_small", 600),
    ("tests/diff/maps/Monster_Arena_4x12", 1320),
    ("tests/diff/maps/BigWorld_streaming_test", 600),
    ("tests/diff/maps/monster_bodies", 360),
    ("tests/diff/maps/monster_gravity", 360),
    ("tests/diff/maps/portal_monsters_patrol", 900),
    ("tests/diff/maps/soma_brushes", 360),
    ("tests/diff/maps/soma_pile", 360),
];

#[test]
fn simulation_digests_are_the_same_on_every_machine() {
    let now = MAPS.map(|(map, ticks)| {
        let path = workspace_root().join(format!("{map}.json"));
        let digest = digest_of_play(&path, ticks).unwrap_or_else(|e| panic!("{map}: {e}"));
        (map.rsplit('/').next().unwrap().to_string(), digest)
    });
    check_digests(&now);
}
