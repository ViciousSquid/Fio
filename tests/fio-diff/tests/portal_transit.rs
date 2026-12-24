//! The player's portal transit, against the Python oracle.
//!
//! The shipped trace script never takes the player through an aperture on
//! `maps/Portal_Test.json`, so `tests/diff/fixtures/portals` holds traces of the
//! same map under other scripted inputs
//! (`diff/python/emit_portal_transit.py`): straight through `Portal_2` and
//! backwards out of `Portal_1` again, and through at an angle while
//! turning. The player's position and view must match on every tick.

use fio_diff::{replay_file, workspace_root, Verdict};

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn player_goes_through_portals_as_python_does() {
    let dir = workspace_root().join("tests/diff/fixtures/portals");
    let mut seen = 0;
    for name in [
        "Portal_Test_there_and_back.json",
        "Portal_Test_oblique.json",
    ] {
        let path = dir.join(name);
        let report = replay_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for component in ["player_pos", "player_angle", "player_health", "thing_pos"] {
            assert_eq!(report.get(component), &Verdict::Same, "{name}: {component}");
        }
        seen += 1;
    }
    assert_eq!(seen, 2);
}
