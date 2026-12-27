//! A map without navigation gets a mesh while it is played: when it comes is
//! one of the things the play is told, and all else follows from that.

use fio_json::Value;
use fio_nav::scouted::{self, Order};
use fio_nav::{Kinds, Navigation, P3};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn brush(id: &str, lo: P3, hi: P3) -> String {
    let (c, s) = ([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0), [0, 1, 2].map(|k| hi[k] - lo[k]));
    format!(r#"{{"id":"{id}","name":"{id}","pos":{c:?},"size":{s:?}}}"#)
}

fn thing(kind: &str, id: &str, pos: P3, more: &str) -> String {
    format!(r#"{{"type":"{kind}","pos":{pos:?},"properties":{{"id":"{id}","name":"{id}"{more}}}}}"#)
}

/// Two rooms, the way between them at the far end of the wall; each of
/// `monsters` walks (or flies) from the one to the other and back.
fn world(monsters: &[&str], wall: f64) -> World {
    let b = [
        brush("floor", [-600.0, -16.0, -600.0], [600.0, 0.0, 600.0]),
        brush("wall", [-16.0, 0.0, -600.0], [16.0, 256.0, wall]),
        brush("north", [-600.0, 0.0, -616.0], [600.0, 256.0, -600.0]),
        brush("south", [-600.0, 0.0, 600.0], [600.0, 256.0, 616.0]),
        brush("west", [-616.0, 0.0, -616.0], [-600.0, 256.0, 616.0]),
        brush("east", [600.0, 0.0, -616.0], [616.0, 256.0, 616.0]),
        brush("roof", [-616.0, 256.0, -616.0], [616.0, 272.0, 616.0]),
    ];
    let mut t = vec![thing("playerstart", "Start", [-500.0, 96.0, 500.0], r#","primary":true"#)];
    for (i, kind) in monsters.iter().enumerate() {
        let z = -450.0 + 100.0 * i as f64;
        for (n, x, next) in [("a", -400.0, "b"), ("b", 400.0, "a")] {
            t.push(thing("pathnode", &format!("{n}{i}"), [x, 40.0, z], &format!(r#","next_node":"{next}{i}","radius":48,"wait_time":0"#)));
        }
        let walks = format!(r#","monster_type":"{kind}","sprite_width":64,"sprite_height":80,"health":100,"damage":0,"wake_on_sight":false,"non_hostile":true,"patrol":true,"patrol_target":"b{i}","patrol_mode":"loop""#);
        t.push(thing("monster", &format!("m{i}"), [-400.0, 48.0, z], &walks));
    }
    World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#, b.join(","), t.join(","))).unwrap()).unwrap()
}

fn begin(monsters: &[&str], nav: Option<&Navigation>) -> (PlaySession, World) {
    let mut w = world(monsters, 440.0);
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players.vitals.god_mode = true;
    s.set_navigation(&w, nav.map(|n| Arc::new(n.clone())));
    (s, w)
}

fn made(order: &Order) -> Vec<fio_nav::Mesh> {
    let mut all = Vec::new();
    order.run(&AtomicBool::new(false), |m| all.push(m.mesh));
    all
}

fn tick(s: &mut PlaySession, w: &mut World) {
    s.step(w, &TickInput::default());
    s.step_monster_ai(w);
}

fn places(w: &World) -> Vec<[u64; 3]> {
    w.things.pos.iter().map(|p| p.to_array().map(f64::to_bits)).collect()
}

fn x_of(w: &World, id: &str) -> f64 {
    let row = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id).unwrap();
    w.things.pos[row].x
}

#[test]
fn a_map_without_a_mesh_gets_one_for_those_who_are_there() {
    let (mut s, w) = begin(&["human"], None);
    let order = s.nav_order(&w).expect("a walker has no mesh");
    assert_eq!(order.kinds, Kinds { walkers: true, flyers: false });
    let meshes = made(&order);
    assert_eq!(meshes.len(), 1);
    assert!(meshes[0].scouted && !meshes[0].stamp.is_empty() && meshes[0].nodes.len() > 2);
    assert_eq!(meshes, made(&order), "the same map, the same mesh, its UUIDs too");
    assert!(s.nav_order(&w).is_none(), "it is asked for once");
    // Nobody there: nothing is done.
    let (mut s, w) = begin(&[], None);
    assert!(s.nav_order(&w).is_none());
    // One of each kind.
    let (mut s, w) = begin(&["human", "flying"], None);
    let kinds: Vec<bool> = made(&s.nav_order(&w).unwrap()).iter().map(fio_nav::Mesh::flies).collect();
    assert_eq!(kinds, [false, true]);
}

#[test]
fn monsters_go_by_it_from_then_on_and_the_same_each_time() {
    let run = |give: Option<usize>| {
        let (mut s, mut w) = begin(&["human", "human"], None);
        let meshes = made(&s.nav_order(&w).unwrap());
        let mut furthest = f64::MIN;
        for t in 0..1800 {
            if give == Some(t) {
                assert_eq!(s.give_meshes(&w, &meshes).len(), 1);
            }
            tick(&mut s, &mut w);
            furthest = furthest.max(x_of(&w, "m0"));
        }
        (places(&w), furthest)
    };
    let (with, there) = run(Some(200));
    assert!(there > 300.0, "it gets to the other room: {there}");
    assert_eq!(run(Some(200)).0, with, "given at the same tick it is the same play");
    let (without, stays) = run(None);
    assert!(stays < 100.0, "without one it stays behind the wall: {stays}");
    assert_ne!(without, with);
}

#[test]
fn a_save_has_the_meshes_that_came() {
    let (mut s, mut w) = begin(&["human", "human", "flying"], None);
    let meshes = made(&s.nav_order(&w).unwrap());
    let mut loaded: Option<(PlaySession, World)> = None;
    for t in 0..900 {
        // The one for the flyers comes later than the other, and after it a
        // save is made.
        match t {
            90 => assert_eq!(s.give_meshes(&w, &meshes[..1]).len(), 1),
            300 => assert_eq!(s.give_meshes(&w, &meshes).len(), 2),
            333 => {
                let saved = Value::from(s.capture_save(&w, "maps/x.json", "now"));
                let saved = fio_json::parse(&fio_json::dumps_compact(&saved)).unwrap().as_object().unwrap().clone();
                // The map itself has none, where it is loaded.
                let (mut s, mut w) = begin(&["human", "human", "flying"], None);
                s.restore_save(&mut w, fio_format::savegame::plan(saved, None, "maps/x.json", true).unwrap());
                assert_eq!(s.give_meshes(&w, &meshes).len(), 2, "they are there already");
                loaded = Some((s, w));
            }
            _ => {}
        }
        tick(&mut s, &mut w);
        if let Some((s, w2)) = &mut loaded {
            tick(s, w2);
            assert_eq!(places(w2), places(&w), "another play at {t}");
        }
    }
}

#[test]
fn what_somebody_made_is_left_alone() {
    let (mut s, w) = begin(&["human"], None);
    let mut nav = Navigation::of(Kinds::NONE);
    let mesh = made(&s.nav_order(&w).unwrap()).remove(0);
    assert!(scouted::put(&mut nav, mesh.clone()));
    // Scouted, and the map is as it was: nothing to do.
    let (mut s, w) = begin(&["human"], Some(&nav));
    assert!(made(&s.nav_order(&w).unwrap()).is_empty());
    // The wall is another: it is made anew, in its place.
    let mut w = world(&["human"], -440.0);
    let mut s = PlaySession::start(&mut w).unwrap();
    s.set_navigation(&w, Some(Arc::new(nav.clone())));
    let anew = made(&s.nav_order(&w).unwrap()).remove(0);
    assert_eq!(anew.id, mesh.id);
    assert_ne!(anew.stamp, mesh.stamp);
    assert_eq!(s.give_meshes(&w, std::slice::from_ref(&anew)).len(), 1);
    // Promoted, or edited: it stays, whatever the map is.
    nav.meshes[0].scouted = false;
    let mut w = world(&["human"], -440.0);
    let mut s = PlaySession::start(&mut w).unwrap();
    s.set_navigation(&w, Some(Arc::new(nav.clone())));
    assert!(s.nav_order(&w).is_none());
    assert!(s.give_meshes(&w, &[anew]).is_empty());
}

#[test]
fn what_is_being_recorded_is_left_alone() {
    let (mut s, w) = begin(&["human", "flying"], None);
    let meshes = made(&s.nav_order(&w).unwrap());
    s.nav_record(None).unwrap();
    let id = s.nav_recorder().unwrap().mesh.clone();
    assert_eq!(meshes[0].id, id);
    assert_eq!(s.give_meshes(&w, &meshes), [meshes[1].id.clone()]);
    // The document that is recorded into has the other.
    assert!(!s.nav_recorder().unwrap().nav.mesh(&meshes[1].id).unwrap().nodes.is_empty());
}
