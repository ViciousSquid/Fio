//! A sky cycle that moves the sun (`hd_sun_azimuth`, `hd_sun_elevation` in
//! its keyframes): evenly, the short way round, in steps too small to see,
//! and with it the lamps that stand in for it (`follows_sun`).

use fio_json::{Map, Value};
use fio_sim::sky_cycle::{self as sc, SkyCycleRuntime};
use fio_sim::writes::WriteLog;
use fio_world::World;

fn start(cycle: &str) -> Value {
    fio_json::parse(&format!(
        r#"{{"type": "playerstart", "pos": [0, 0, 0], "properties": {{"primary": true,
            "sky_image": "a.webp", "hd_sky": "panorama", "hd_sun": true, "sky_cycle": {cycle}}}}}"#
    ))
    .unwrap()
}

fn world(cycle: &str, more: &[&str]) -> World {
    let mut things = vec![start(cycle)];
    things.extend(more.iter().map(|t| fio_json::parse(t).unwrap()));
    let mut doc = Map::new();
    doc.insert("brushes", Value::Array(Vec::new()));
    doc.insert("things", Value::Array(things));
    World::from_level(&Value::Object(doc)).unwrap()
}

/// The sun's bearing and height, and the way toward it, tick by tick.
fn course(cycle: &str, ticks: usize) -> (Vec<[f64; 2]>, u64) {
    let mut w = world(cycle, &[]);
    let (mut s, mut log) = (SkyCycleRuntime::default(), WriteLog::default());
    assert!(s.start(&mut w, &mut log, Some(0)));
    let first = s.look_version();
    let mut out = Vec::new();
    for _ in 0..ticks {
        s.update(&mut w, &mut log, 1.0 / 60.0);
        let hd = s.frame().unwrap().hd_sky.clone().unwrap();
        out.push([hd.sun_azimuth, hd.sun_elevation]);
    }
    (out, s.look_version() - first)
}

const ACROSS: &str = r#"{"ease": "linear", "stage_seconds": 60, "keyframes": [
    {"hd": {"hd_sun_azimuth": 100, "hd_sun_elevation": 20}},
    {"hd": {"hd_sun_azimuth": 250, "hd_sun_elevation": 50}}]}"#;

#[test]
fn the_sun_moves_evenly_and_in_steps_too_small_to_see() {
    let (at, looks) = course(ACROSS, 3600);
    for (i, a) in at.iter().enumerate() {
        // (The frame is up to a tenth of a second old.)
        let t = (i + 1) as f64 / 3600.0;
        assert!((a[0] - (100.0 + 150.0 * t)).abs() < 0.45, "{i}: {a:?}");
        assert!((a[1] - (20.0 + 30.0 * t)).abs() < 0.1, "{i}: {a:?}");
    }
    // Ten frames a second at most, whatever the sun does.
    assert!(looks <= 600, "{looks} looks in a minute");
    // Slower than that the steps are of a tenth of a degree, not of a 512th
    // of the way (0.3).
    let (at, looks) = course(&ACROSS.replace("60", "600"), 3600);
    let step = |w: &[[f64; 2]]| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
    let widest = at.windows(2).map(step).fold(0.0, f64::max);
    assert!((0.05..0.125).contains(&widest), "{widest}");
    assert!(
        (100..200).contains(&looks),
        "{looks} looks in a minute of ten"
    );
}

#[test]
fn it_goes_the_short_way_past_north() {
    let over = |from: f64, to: f64| {
        let text = format!(
            r#"{{"ease": "linear", "stage_seconds": 10, "keyframes": [
                {{"hd": {{"hd_sun_azimuth": {from}}}}}, {{"hd": {{"hd_sun_azimuth": {to}}}}}]}}"#
        );
        let cycle = sc::parse(Some(&fio_json::parse(&text).unwrap())).unwrap();
        [0.25, 0.5, 0.75].map(|t| {
            let hd = sc::blend_hd(&cycle, 0, 1, t, &Map::new());
            hd.get("hd_sun_azimuth").unwrap().as_f64().unwrap()
        })
    };
    assert_eq!(over(350.0, 30.0), [0.0, 10.0, 20.0]);
    assert_eq!(over(30.0, 350.0), [20.0, 10.0, 0.0]);
    // Any other as before, and half a turn upward: east, south, west.
    assert_eq!(over(150.0, 290.0), [185.0, 220.0, 255.0]);
    assert_eq!(over(90.0, 270.0), [135.0, 180.0, 225.0]);
}

/// Classic's sun is a lamp far off: with `follows_sun` it goes round what it
/// shines at as the sun does, seldom, and Stop has it back.
#[test]
fn a_lamp_goes_with_the_sun() {
    let lamp = r#"{"type": "light", "pos": [-3863, 2891, 789], "properties": {"name": "Sun",
        "intensity": 9, "spot_enabled": true, "spot_yaw": 345.28, "spot_pitch": -42.62,
        "follows_sun": true, "sun_aim": [-824, 0, 1587]}}"#;
    let still = lamp.replace(r#""follows_sun": true"#, r#""follows_sun": false"#);
    let mut w = world(ACROSS, &[lamp, &still]);
    let (was, props) = (w.things.pos[1], w.things.props[1].clone());
    let aim = fio_math::DVec3::new(-824.0, 0.0, 1587.0);
    let away = (was - aim).length();
    let (mut s, mut log) = (SkyCycleRuntime::default(), WriteLog::default());
    s.start(&mut w, &mut log, Some(0));
    let (mut puts, mut last) = (0, w.things.pos[1]);
    for _ in 0..3600 {
        s.update(&mut w, &mut log, 1.0 / 60.0);
        let at = w.things.pos[1];
        puts += usize::from(at != last);
        last = at;
        let hd = s.frame().unwrap().hd_sky.clone().unwrap();
        let (a, e) = (hd.sun_azimuth.to_radians(), hd.sun_elevation.to_radians());
        let sun = fio_math::DVec3::new(a.sin() * e.cos(), e.sin(), a.cos() * e.cos());
        assert!(((at - aim).length() - away).abs() < 1e-6);
        assert!((at - aim).normalize_or_zero().dot(sun) > sc::LAMP_STEP.to_radians().cos() - 1e-9);
        // It faces what it shines at.
        let num = |k: &str| {
            w.things.props[1]
                .get(k)
                .unwrap()
                .as_f64()
                .unwrap()
                .to_radians()
        };
        let (yaw, pitch) = (num("spot_yaw"), num("spot_pitch"));
        let way = fio_math::DVec3::new(
            yaw.cos() * pitch.cos(),
            pitch.sin(),
            -yaw.sin() * pitch.cos(),
        );
        assert!(way.dot((aim - at).normalize_or_zero()) > 1.0 - 1e-9);
    }
    assert!((300..=600).contains(&puts), "{puts} times in a minute");
    assert_eq!(w.things.pos[2], was, "one that does not follow it stays");
    log.restore(&mut w, fio_sim::writes::StopPolicy::RestoreAuthored);
    assert_eq!((w.things.pos[1], &w.things.props[1]), (was, &props));
}
