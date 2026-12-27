//! Lights that follow a picture.

use fio_json::{dumps_compact, Value};
use fio_sim::texture_light::{gain_of, measure, region_of, tinted, TextureLights};
use fio_sim::writes::WriteLog;

fn root() -> std::path::PathBuf {
    fio_sim::assets::default_project_root()
}

#[test]
fn pictures_have_their_colours_and_times() {
    let wants = [
        ("effects/fire01.gif".to_string(), None),
        ("effects/fire01.gif".to_string(), Some([0.0, 0.0, 0.25, 0.5])),
        ("curtains.png".to_string(), None),
        ("ceiling_tile.png".to_string(), None),
        ("no such.png".to_string(), None),
    ];
    let got = measure(&mut fio_sim::assets::Assets::new(&root()), &wants);
    let at = |i: usize| got[i].as_ref().unwrap();
    // A fire: 20 ms a picture, and red before green before blue.
    assert!(at(0).ends.len() > 10 && at(0).ends.iter().enumerate().all(|(i, e)| (e - 0.02 * (i + 1) as f64).abs() < 1e-9));
    assert!(at(0).colours.iter().all(|c| c[0] > c[1] && c[1] > c[2] && c[0] > 50.0));
    // Its upper corner is dark.
    assert_eq!(at(1).colours[0].map(f64::from), [0.0; 3]);
    // One picture; red curtains, a near white tile.
    assert_eq!((at(2).colours.len(), at(3).colours.len()), (1, 1));
    let (red, white) = (at(2).colours[0], at(3).colours[0]);
    assert!(red[0] > 100.0 && red[1] < 5.0, "{red:?}");
    assert!(white.iter().all(|c| (*c - 218.0).abs() < 4.0), "{white:?}");
    assert!(got[4].is_none());
}

#[test]
fn stored_values_and_tints_are_read() {
    let near = |a: [f64; 3], b: [f64; 3]| assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.1001), "{a:?} {b:?}");
    near(tinted([100.0, 200.0, 50.0], [255.0; 3], 1.0), [100.0, 200.0, 50.0]);
    near(tinted([100.0, 200.0, 50.0], [51.0, 0.0, 255.0], 2.0), [40.0, 0.0, 100.0]);
    near(tinted([100.0, 200.0, 50.0], [255.0; 3], 0.0), [0.0; 3]);
    // Never brighter than white.
    assert!(tinted([100.0, 200.0, 50.0], [255.0; 3], 40.0).iter().all(|c| *c <= 255.0));
    let region = |t: &str| region_of(Some(&fio_json::parse(t).unwrap()));
    for all in ["null", "1", "[]", "[0, 0, 1, 1]", "[1, 1, 0, 0]", "[0, 0, 1]", "[null, 0, 1, 1]"] {
        assert_eq!(region(all), None, "{all}");
    }
    assert_eq!(region("[-1, 0.12345, 0.5, 9]"), Some([0.0, 0.1235, 0.5, 1.0]));
    assert_eq!(region(r#"["0.25", 0, "1", 1]"#), Some([0.25, 0.0, 1.0, 1.0]));
    let gain = |t: &str| gain_of(Some(&fio_json::parse(t).unwrap()));
    for (text, want) in [("null", 1.0), ("0", 0.0), ("-4", 0.0), ("3.2", 3.2), (r#""2.5""#, 2.5), (r#""x""#, 1.0), ("1000", 64.0)] {
        assert_eq!(gain(text), want, "{text}");
    }
}

/// The conference room's lights through a run, a save and a load.
#[test]
fn the_conference_room_follows_its_picture() {
    let map = fio_json::parse_bytes(&std::fs::read(root().join("maps/conference_room.json")).unwrap()).unwrap();
    let load = || fio_app::mapview::load_doc(&map).unwrap();
    let (mut w, mut log) = (load(), WriteLog::default());
    let mut lights = TextureLights::start(&w, &root());
    let followers: Vec<_> = lights.things().collect();
    assert_eq!(followers.len(), 4);
    let colours = |w: &fio_world::World| -> Vec<Option<Value>> {
        w.things.props.iter().map(|p| p.get("colour").cloned()).collect()
    };
    let rows: Vec<usize> = followers.iter().map(|h| w.things.row(*h).unwrap()).collect();
    let authored = colours(&w);
    let mut seen = std::collections::BTreeSet::new();
    let mut run = |lights: &mut TextureLights, w: &mut fio_world::World, log: &mut WriteLog, steps: usize| {
        for _ in 0..steps {
            lights.update(w, log, 1.0 / 120.0);
            seen.insert(dumps_compact(w.things.props[rows[0]].get("colour").unwrap()));
        }
    };
    run(&mut lights, &mut w, &mut log, 30);
    lights.set_tint(followers[0], [255.0, 0.0, 300.0]);
    run(&mut lights, &mut w, &mut log, 60);
    assert!(seen.len() > 5, "{seen:?}");
    let now = colours(&w);
    for (r, (now, was)) in now.iter().zip(&authored).enumerate() {
        // Only the followers change; the tinted one has no green.
        assert_eq!(now != was, rows.contains(&r), "thing {r}");
    }
    assert_eq!(now[rows[0]].as_ref().unwrap().as_vec3().unwrap()[1], 0.0);
    let saved = lights.snapshot(&w);

    let (mut w, mut log) = (load(), WriteLog::default());
    let mut lights = TextureLights::start(&w, &root());
    lights.restore(&mut w, &mut log, Some(&saved));
    assert_eq!(colours(&w), now);
    assert_eq!(dumps_compact(&lights.snapshot(&w)), dumps_compact(&saved));
}
