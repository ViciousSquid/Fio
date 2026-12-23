//! Terrains on top of others, and the solid walls round a terrain (both
//! Rust only): a player walked at them.

use fio_physics::Terrain;
use fio_sim::input::{Keys, TickInput};
use fio_sim::session::PlaySession;
use fio_world::World;

/// The walls' foot of a flat terrain at 0, and the height of the one on top.
const FOOT: f64 = -320.0;
const TOP: f64 = 300.0;

fn ground(x: [i32; 2], y: f64, more: &str) -> String {
    let [x0, x1] = x;
    format!(
        r#"{{"enabled":true,"chunk_size":1024,"mesh_scale":1,"offset_y":{y:?},"min_chunk_x":{x0},"max_chunk_x":{x1},"min_chunk_z":-2,"max_chunk_z":1,"custom_biome":{{"base_height":0,"height_scale":0,"mountains_enabled":false,"valleys_enabled":false,"plateaus_enabled":false}}{more}}}"#
    )
}

/// A box of a brush from `lo` to `hi`; with `ramp`, only what is under the
/// slope from its low-X foot to its high-X top.
fn brush(lo: [f64; 3], hi: [f64; 3], ramp: bool) -> String {
    let at: [f64; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let size: [f64; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
    let mut planes = vec![
        ([1.0, 0.0, 0.0], hi[0]),
        ([-1.0, 0.0, 0.0], -lo[0]),
        ([0.0, 1.0, 0.0], hi[1]),
        ([0.0, -1.0, 0.0], -lo[1]),
        ([0.0, 0.0, 1.0], hi[2]),
        ([0.0, 0.0, -1.0], -lo[2]),
    ];
    if ramp {
        let len = (size[0] * size[0] + size[1] * size[1]).sqrt();
        let n = [-size[1] / len, size[0] / len, 0.0];
        planes.push((n, n[0] * lo[0] + n[1] * lo[1]));
    }
    let planes: Vec<String> = planes.iter().map(|(n, d)| format!(r#"{{"n":{n:?},"d":{d:?},"texture":"Dev/256.jpg"}}"#)).collect();
    let shape = if ramp { format!(r#","geometry":{{"planes":[{}]}}"#, planes.join(",")) } else { String::new() };
    format!(r#"{{"id":"b{:?}","is_trigger":false,"pos":{at:?},"size":{size:?}{shape}}}"#, lo[0])
}

/// A floor at the foot of the lower terrain's walls, past its low-X side.
fn floor() -> String {
    brush([-6000.0, FOOT - 64.0, -2048.0], [-2048.0, FOOT, 2048.0], false)
}

fn play(lower: &str, upper: &str, brushes: &[String], x: f64) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":3,"terrain_data":{},"additional_terrains":[{}],"brushes":[{}],"things":[{{"type":"playerstart","pos":[{x:?},{:?},10.0],"properties":{{"name":"Start","primary":true,"angle":180}}}}]}}"#,
        ground([-2, 1], 0.0, lower),
        ground([0, 1], TOP, &format!(r#","stacked":true{upper}"#)),
        brushes.join(","),
        if x < -2048.0 { FOOT + 64.0 } else { 64.0 },
    );
    let mut w = fio_diff::load_world_doc(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players.vitals.god_mode = true;
    (w, s)
}

/// Walk towards +X for `ticks`: where its feet have been.
fn walk(s: &mut PlaySession, w: &mut World, ticks: usize) -> Vec<[f64; 3]> {
    let on = TickInput { keys: Keys::W, ..Default::default() };
    (0..ticks)
        .map(|_| {
            s.step(w, &on);
            let p = &s.players.body;
            [p.pos.x as f64, p.pos.y as f64 - p.height / 2.0, p.pos.z as f64]
        })
        .collect()
}

const BLOCKS: &str = r#","appearance":{"terrace_mode":"blocks","block_size":32,"terrace_step":4,"strata_blocks":true}"#;
const STYLES: [&str; 2] = ["", BLOCKS];

#[test]
fn a_strata_wall_stops_a_walker() {
    for style in STYLES {
        let (mut w, mut s) = play(style, style, &[floor()], -3400.0);
        let way = walk(&mut s, &mut w, 600);
        let last = way.last().unwrap();
        assert!(way.iter().all(|p| p[0] < -2048.0 && p[1] < FOOT + 20.0), "{style}: {last:?}");
        assert!(last[0] > -2300.0, "{style}: it got to the wall: {last:?}");
        // And the cliff of the one on top.
        let (mut w, mut s) = play(style, style, &[], -900.0);
        let way = walk(&mut s, &mut w, 600);
        let last = way.last().unwrap();
        assert!(way.iter().all(|p| p[0] < 0.0 && p[1] < 80.0), "{style}: {last:?}");
        assert!(last[0] > -120.0 && last[1].abs() < 20.0, "{style}: it got to the cliff: {last:?}");
    }
}

#[test]
fn a_terrain_that_is_not_solid_has_no_wall() {
    for style in STYLES {
        let loose = format!(r#"{style},"solid":false"#);
        let (mut w, mut s) = play(style, &loose, &[], -900.0);
        let last = *walk(&mut s, &mut w, 400).last().unwrap();
        assert!(last[0] > 200.0 && last[1].abs() < 20.0, "{style}: through it, on the lower: {last:?}");
        let (mut w, mut s) = play(&loose, &loose, &[floor(), brush([-2048.0, FOOT - 64.0, -500.0], [2048.0, FOOT, 500.0], false)], -2600.0);
        let last = *walk(&mut s, &mut w, 400).last().unwrap();
        assert!(last[0] > -1500.0 && last[1] < FOOT + 20.0, "{style}: under the ground: {last:?}");
        assert!(!s.terrain.as_ref().is_some_and(|t| t.has_sides()));
    }
}

#[test]
fn brush_ramps_go_from_the_foot_of_the_lower_to_the_top() {
    let ramps = [
        floor(),
        brush([-3000.0, FOOT, -100.0], [-2048.0, 0.0, 100.0], true),
        brush([-900.0, 0.0, -100.0], [0.0, TOP, 100.0], true),
    ];
    for style in STYLES {
        let (mut w, mut s) = play(style, style, &ramps, -3400.0);
        let way = walk(&mut s, &mut w, 1300);
        let last = way.last().unwrap();
        assert!(last[0] > 100.0 && (last[1] - TOP).abs() < 20.0, "{style}: {last:?}");
        // Never lifted, never held up.
        let jump = way.windows(2).map(|p| p[1][1] - p[0][1]).fold(0.0, f64::max);
        assert!(jump < 8.0, "{style}: lifted {jump}");
        assert!(way.iter().all(|p| p[2].abs() < 90.0), "{style}: pushed off the ramp");
    }
}

/// Steps cut out of the edge with Subtract, from `top` down to `foot`.
fn steps(x: f64, foot: f64, top: f64) -> String {
    let n = ((top - foot) / 16.0) as i32;
    let cuts: Vec<String> = (0..n)
        .map(|k| {
            let (a, y) = (x + k as f64 * 32.0, foot + k as f64 * 16.0);
            format!("[{:?},{y:?},-100.0,{:?},{:?},100.0]", if k == 0 { a - 64.0 } else { a }, a + 32.0, top + 200.0)
        })
        .collect();
    format!(r#","csg_subtractions":[{}]"#, cuts.join(","))
}

#[test]
fn steps_cut_out_of_the_terrains_do_too() {
    for style in STYLES {
        let lower = steps(-2048.0, FOOT, 0.0) + style;
        let upper = steps(0.0, 0.0, TOP) + style;
        let (mut w, mut s) = play(&lower, &upper, &[floor()], -3000.0);
        let way = walk(&mut s, &mut w, 1500);
        let last = way.last().unwrap();
        assert!(last[0] > 700.0 && (last[1] - TOP).abs() < 20.0, "{style}: {last:?}");
        let jump = way.windows(2).map(|p| p[1][1] - p[0][1]).fold(0.0, f64::max);
        assert!(jump < 33.0, "{style}: lifted {jump}");
    }
}

#[test]
fn shots_and_props_meet_the_walls() {
    for style in STYLES {
        let (_, s) = play(style, style, &[], -900.0);
        let t = s.terrain.as_ref().unwrap();
        // Level at each cliff, and over the lower into nothing.
        let hit = t.side_met([-3000.0, -100.0, 10.0], [1.0, 0.0, 0.0], 5000.0).unwrap();
        assert!((-2112.1..=-2047.9).contains(&(hit - 3000.0)), "{style}: {hit}");
        let hit = t.side_met([-900.0, 100.0, 10.0], [1.0, 0.0, 0.0], 5000.0).unwrap();
        assert!((-40.1..=0.1).contains(&(hit - 900.0)), "{style}: {hit}");
        assert_eq!(t.side_met([-3000.0, 400.0, 10.0], [1.0, 0.0, 0.0], 5000.0), None);
        assert_eq!(t.side_met([-3000.0, FOOT - 10.0, 10.0], [1.0, 0.0, 0.0], 5000.0), None);
        // A point of a prop in the cliff goes out of it, not up.
        let push = t.side_at(5.0, 10.0, 10.0, 0.0, 0.0).unwrap();
        assert!(push.way == [-1.0, 0.0] && push.depth >= 5.0 && push.depth < 80.0, "{style}: {push:?}");
        // The ground is the higher of the two.
        assert!((t.height_at(500.0, 0.0).unwrap() - TOP).abs() < 1.0);
        assert!(t.height_at(-500.0, 0.0).unwrap().abs() < 1.0);
    }
}

/// The shipped example, its ramps and its steps, built both ways: from the
/// foot of the lower terrain's strata to the top of the upper one.
#[test]
fn the_example_can_be_climbed_both_ways() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../maps/Terrain_Stacked_Test.json");
    let read = std::fs::read_to_string(path).unwrap();
    for text in [read.clone(), read.replace(r#""terrace_mode":"blocks""#, r#""terrace_mode":"none""#)] {
        let mut out = Vec::new();
        // (Where from; walked so many ticks each way: west, then north.)
        for (z, legs) in [(0.0, [900, 0]), (800.0, [1400, 600])] {
            let doc = text.replace(r#""pos":[2600.0,-456.0,0.0]"#, &format!(r#""pos":[2400.0,-456.0,{z:?}]"#));
            let mut w = fio_diff::load_world_doc(&fio_json::parse(&doc).unwrap()).unwrap();
            let mut s = PlaySession::start(&mut w).unwrap();
            s.players.vitals.god_mode = true;
            let mut way: Vec<[f64; 3]> = Vec::new();
            for (n, keys) in [(legs[0], Keys::W), (legs[1], Keys::D)] {
                for _ in 0..n {
                    let last = way.last().copied().unwrap_or([9e9, 0.0, z]);
                    // West as far as the stairs up, or the summit; north to
                    // the summit.
                    let west = if legs[1] > 0 { -200.0 } else { 0.0 };
                    if if keys == Keys::W { last[0] < west } else { last[2] < -100.0 } {
                        break;
                    }
                    s.step(&mut w, &TickInput { keys, ..Default::default() });
                    let p = &s.players.body;
                    way.push([p.pos.x as f64, p.pos.y as f64 - p.height / 2.0, p.pos.z as f64]);
                }
            }
            let last = *way.last().unwrap();
            let jump = way.windows(2).map(|p| p[1][1] - p[0][1]).fold(0.0, f64::max);
            assert!(way.iter().any(|p| p[1] < -515.0), "it set out from the foot");
            out.push((z, last, jump));
        }
        for (z, last, jump) in out {
            assert!(last[1] > 420.0 && jump < 34.0, "from {z}: {last:?}, lifted {jump} at once");
        }
    }
}

/// Subtract takes ground away; the cliffs' foot stays where it was, but for
/// a cut that goes below it.
#[test]
fn a_cut_leaves_the_walls_foot() {
    let foot = |cut: f64| {
        let cut = format!(r#","csg_subtractions":[[-2100.0,{cut:?},-100.0,-1500.0,200.0,100.0]]"#);
        let (_, s) = play(&cut, "", &[], -900.0);
        s.terrain.as_ref().unwrap().frames().iter().map(|f| f.skirt.as_ref().unwrap().floor).collect::<Vec<_>>()
    };
    assert_eq!(foot(-50.0), foot(500.0));
    assert_eq!(foot(FOOT), foot(500.0));
    assert_eq!(foot(FOOT - 80.0), [FOOT - 80.0; 2]);
}

#[test]
fn walking_off_the_edge_falls_down_the_cliff() {
    for style in STYLES {
        let (mut w, mut s) = play(style, style, &[floor()], -1900.0);
        let back = TickInput { keys: Keys::S, ..Default::default() };
        let mut was: Option<[f64; 2]> = None;
        let still = TickInput::default();
        for k in 0..500 {
            s.step(&mut w, if k < 200 { &back } else { &still });
            let p = &s.players.body;
            let now = [p.pos.x as f64, p.pos.y as f64 - p.height / 2.0];
            if let Some(was) = was {
                assert!(now[1] - was[1] < 8.0, "{style}: lifted from {was:?} to {now:?}");
                assert!((now[0] - was[0]).abs() < 20.0, "{style}: thrown from {was:?} to {now:?}");
            }
            was = Some(now);
        }
        let end = was.unwrap();
        assert!(end[0] < -2048.0 && (end[1] - FOOT).abs() < 1.0, "{style}: {end:?}");
    }
}
