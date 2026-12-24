//! The streaming and the sections each park what is theirs, side by side.

use fio_world::spatial::{NO_TIER, TIER_DORMANT, TIER_NEAR};
use fio_world::store::Parked;
use fio_world::World;

fn world() -> World {
    let text = r#"{"version":5,"brushes":[
        {"id":"b","name":"b","pos":[0,0,0],"size":[8,8,8]},
        {"id":"h","name":"h","pos":[0,0,0],"size":[8,8,8],"hidden":true}],
        "things":[{"type":"monster","pos":[0,0,0],"properties":{"id":"m","name":"m"}}]}"#;
    World::from_level(&fio_json::parse(text).unwrap()).unwrap()
}

#[test]
fn a_brush_is_there_when_neither_has_it_away() {
    let mut w = world();
    let before = w.to_level();
    for first in [true, false] {
        // Whichever let go first, it is away until the other has too.
        w.park_brushes([0, 1], true);
        w.section_brushes([0, 1], true);
        let b = &w.brushes;
        assert!(b.hidden(0) && b.is_parked(0) && b.is_streamed_away(0) && b.is_section_off(0));
        assert_eq!(w.section_off(), 2);
        match first {
            true => w.park_brushes([0, 1], false),
            false => w.section_brushes([0, 1], false),
        }
        let b = &w.brushes;
        assert!(b.hidden(0) && b.is_parked(0));
        assert_eq!(
            (b.is_streamed_away(0), b.is_section_off(0)),
            (!first, first)
        );
        match first {
            true => w.section_brushes([0, 1], false),
            false => w.park_brushes([0, 1], false),
        }
        assert!(!w.brushes.hidden(0) && !w.brushes.is_parked(0));
        assert!(w.brushes.hidden(1), "its record's own hidden is kept");
        assert_eq!(w.section_off(), 0);
    }
    assert_eq!(w.to_level(), before, "no record is written");
}

#[test]
fn a_things_tier_is_the_streamings_again_when_its_section_is_on() {
    let mut w = world();
    let before = w.to_level();
    w.set_tier(0, TIER_NEAR);
    w.section_things([0], Parked::Thing);
    assert_eq!(w.things.tier[0], TIER_DORMANT);
    // What the streaming says meanwhile is kept for after.
    w.set_tier(0, NO_TIER);
    assert_eq!(w.things.tier[0], TIER_DORMANT);
    w.set_tier(0, TIER_NEAR);
    w.section_things([0], Parked::No);
    assert_eq!(w.things.tier[0], TIER_NEAR);
    assert!(!w.things.hidden(0));

    w.section_things([0], Parked::Thing);
    w.park_things([0], Parked::Thing);
    w.unpark_streamed();
    assert!(w.things.is_section_off(0) && w.things.hidden(0));
    assert_eq!(w.things.tier[0], TIER_DORMANT);
    w.unpark_all();
    assert!(!w.things.is_parked(0) && !w.things.hidden(0));
    assert_eq!((w.things.tier[0], w.section_off()), (NO_TIER, 0));
    assert_eq!(w.to_level(), before);
}
