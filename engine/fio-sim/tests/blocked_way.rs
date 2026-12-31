//! What somebody has put in a monster's way, and what one that clears its way
//! does about it (Rust only).

use fio_nav::{LinkKind, Navigation, P3};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_format::ids::SeqUuids;
use fio_world::World;
use std::path::Path;
use std::sync::Arc;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn brush(id: &str, lo: P3, hi: P3) -> String {
    let (c, s) = ([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0), [0, 1, 2].map(|k| hi[k] - lo[k]));
    format!(r#"{{"id":"{id}","name":"{id}","pos":{c:?},"size":{s:?}}}"#)
}

/// Oil drums of so many kilograms.
fn drums(at: &[(f64, f64)], mass: f64) -> Vec<String> {
    let one = |(i, (x, z)): (usize, &(f64, f64))| {
        format!(
            r#"{{"type":"prop_physics","pos":[{x:?},40.0,{z:?}],"properties":{{"type":"prop_physics","name":"drum{i}","id":"drum{i}","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"no_collision":false,"gravity":true,"carry_enabled":true,"mass":{mass:?}}}}}"#
        )
    };
    at.iter().enumerate().map(one).collect()
}

/// A corridor 320 wide along x, open at both ends, and the way round it.
fn corridor() -> Vec<String> {
    vec![
        brush("floor", [-3000.0, -16.0, -3000.0], [3000.0, 0.0, 3000.0]),
        brush("north", [-500.0, 0.0, -900.0], [500.0, 300.0, -160.0]),
        brush("south", [-500.0, 0.0, 160.0], [500.0, 300.0, 2000.0]),
    ]
}

/// Where a walker sent through the corridor is after so many seconds, where
/// the drums are then, and the farthest it was from the corridor.
fn goes(walls: &[String], drums: &[String], more: &str, seconds: f64) -> (P3, Vec<P3>, f64) {
    let start = r#"{"type":"playerstart","pos":[2900,40,2900],"properties":{"id":"Start","name":"Start","primary":true,"angle":0}}"#;
    let walker = format!(
        r#"{{"type":"monster","pos":[-900.0,96.0,0.0],"properties":{{"id":"m","name":"m","monster_type":"human","sprite_width":128,"sprite_height":192,"health":100,"damage":0,"wake_on_sight":false,"non_hostile":true,"walk_to":"900 0 0"{more}}}}}"#
    );
    let things = [&[start.to_string(), walker], drums].concat().join(",");
    let text = format!(r#"{{"version":5,"mass_unit":"kg","brushes":[{}],"things":[{things}]}}"#, walls.join(","));
    let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let mut s = PlaySession::start_in(&mut w, Path::new(ROOT)).unwrap();
    s.players.vitals.god_mode = true;
    let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
    let m = &mut nav.meshes[0];
    let at = [[-800.0, 0.0], [800.0, 0.0], [-800.0, -1200.0], [800.0, -1200.0]];
    let n: Vec<String> = at.iter().map(|p| m.add_node([p[0], 0.0, p[1]], &mut ids)).collect();
    for (a, b) in [(0, 1), (0, 2), (2, 3), (3, 1)] {
        let id = m.add_link(&n[a], &n[b], &mut ids).unwrap();
        m.link_mut(&id).unwrap().kind = LinkKind::Walk;
    }
    s.set_navigation(&w, Some(Arc::new(nav)));
    let place = |w: &World, id: &str| {
        let row = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id).unwrap();
        w.things.pos[row].to_array()
    };
    let mut far = 0.0f64;
    for tick in 0..(seconds * 60.0) as usize {
        if tick % 30 == 0 && std::env::var_os("TRACE").is_some() {
            let [x, _, z] = place(&w, "m");
            print!("{x:.0},{z:.0} ");
        }
        s.step(&mut w, &TickInput::default());
        s.step_monster_ai(&mut w);
        far = far.max(place(&w, "m")[2].abs());
    }
    let there = (0..drums.len()).map(|i| place(&w, &format!("drum{i}"))).collect();
    (place(&w, "m"), there, far)
}

const CLEARS: &str = r#","moves_props":true"#;
const ACROSS: [(f64, f64); 5] = [(0.0, -120.0), (0.0, -60.0), (0.0, 0.0), (0.0, 60.0), (0.0, 120.0)];

fn there(p: P3) -> bool {
    (p[0] - 900.0).hypot(p[2]) < 60.0
}

#[test]
fn it_steps_round_what_nobody_can_lift() {
    let floor = &corridor()[..1];
    let drum = drums(&[(0.0, 0.0)], 900.0);
    let (p, _, far) = goes(floor, &drum, CLEARS, 26.0);
    assert!(there(p) && far > 60.0 && far < 400.0, "{p:?} {far}");
}

#[test]
fn it_takes_what_bars_its_way_and_throws_it() {
    let (p, drums, far) = goes(&corridor(), &drums(&ACROSS, 150.0), CLEARS, 40.0);
    println!("{p:?} {drums:?}");
    assert!(there(p), "{p:?}");
    assert!(far < 400.0, "it went through: {far}");
    assert!(drums.iter().any(|d| d[0].abs() > 100.0), "{drums:?}");
}

#[test]
fn it_goes_another_way_round_what_it_cannot_lift() {
    let (p, stay, far) = goes(&corridor(), &drums(&ACROSS, 900.0), CLEARS, 60.0);
    println!("{p:?} {stay:?} {far}");
    assert!(there(p) && far > 900.0, "{p:?} {far}");
    // It has not seen that before it got there; and one that does not mind
    // its way stands before them for ever.
    let (p, _, _) = goes(&corridor(), &drums(&ACROSS, 900.0), "", 40.0);
    assert!(!there(p), "{p:?}");
}

/// Close under a ledge, with drums it goes round in mind: its own way past
/// those leaves alone the node on top, which it was held on its way to.
#[test]
fn its_own_way_does_not_try_for_the_same_node_for_ever() {
    let ledge = brush("ledge", [1300.0, 0.0, -600.0], [1900.0, 160.0, 60.0]);
    let walls = [corridor(), vec![ledge]].concat().join(",");
    let start = r#"{"type":"playerstart","pos":[-2900,40,2900],"properties":{"id":"Start","name":"Start","primary":true,"angle":0}}"#;
    let walker = r#"{"type":"monster","pos":[-300.0,96.0,0.0],"properties":{"id":"m","name":"m","monster_type":"human","sprite_width":128,"sprite_height":192,"health":100,"damage":0,"wake_on_sight":false,"non_hostile":true,"moves_props":true,"walk_to":"900 0 0"}}"#;
    let things = [vec![start.to_string(), walker.to_string()], drums(&ACROSS, 900.0)].concat().join(",");
    let text = format!(r#"{{"version":5,"mass_unit":"kg","brushes":[{walls}],"things":[{things}]}}"#);
    let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let mut s = PlaySession::start_in(&mut w, Path::new(ROOT)).unwrap();
    s.players.vitals.god_mode = true;
    let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
    let m = &mut nav.meshes[0];
    let at = [[1810.0, 160.0, -60.0], [1770.0, 0.0, 190.0], [2800.0, 0.0, 600.0]];
    let n = at.map(|p| m.add_node(p, &mut ids));
    for a in [0, 1] {
        let id = m.add_link(&n[a], &n[2], &mut ids).unwrap();
        m.link_mut(&id).unwrap().kind = LinkKind::Walk;
    }
    s.set_navigation(&w, Some(Arc::new(nav)));
    let mut run = |s: &mut PlaySession, w: &mut World, seconds: usize| {
        for _ in 0..seconds * 60 {
            s.step(w, &TickInput::default());
            s.step_monster_ai(w);
        }
        let row = (0..w.things.len()).find(|&r| &*w.things.ids[r] == "m").unwrap();
        (w.things.handle(row), w.things.pos[row].to_array())
    };
    let (walker, p) = run(&mut s, &mut w, 8);
    assert!(p[0] < 0.0, "it stands before the drums: {p:?}");
    w.set_thing_property(walker, "walk_to", fio_json::Value::from("2800 0 600"));
    s.write_log_mut().set_thing_pos(&mut w, walker, fio_math::DVec3::new(1906.0, 96.0, 0.0), false);
    let (_, p) = run(&mut s, &mut w, 20);
    assert!((p[0] - 2800.0).hypot(p[2] - 600.0) < 60.0, "{p:?}");
}

/// What is left of a wall or of somebody is nothing to go round, though nobody
/// could take it up.
#[test]
fn it_walks_through_debris() {
    let gone = |d: String| d.replace(r#""carry_enabled":true"#, r#""carry_enabled":false,"is_debris":true"#);
    let bits: Vec<String> = drums(&ACROSS, 20.0).into_iter().map(gone).collect();
    let (at, _, far) = goes(&corridor(), &bits, CLEARS, 45.0);
    assert!(there(at) && far < 160.0, "{at:?} {far}");
}
