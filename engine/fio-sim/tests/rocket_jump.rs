//! A walker with a rocket launcher gets up to the ledges of DM_Retro that one
//! can only drop from, by a rocket at its own feet (Rust only).

use fio_nav::{LinkKind, Navigation, P3};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;
use std::path::Path;
use std::sync::Arc;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

struct Went {
    leapt: bool,
    there: bool,
    health: i64,
    rockets: i64,
}

/// One at `from` that is to be at `to`.
fn goes(level: &str, nav: &Arc<Navigation>, from: P3, to: P3, more: &str) -> Went {
    let one = format!(
        r#"{{"type":"monster","pos":[{},{},{}],"properties":{{"id":"m","name":"m","monster_type":"human","sprite_width":70,"sprite_height":100,"health":100,"damage":25,"wake_on_sight":false,"non_hostile":true,"walk_to":"{} {} {}","uses_weapons":true,"limited_ammo":true,"inventory_enabled":true{more}}}}}"#,
        from[0], from[1] + 50.0, from[2], to[0], to[1], to[2]
    );
    let text = level.replacen(r#""things": ["#, &format!(r#""things": [{one},"#), 1);
    let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let mut s = PlaySession::start_in(&mut w, Path::new(ROOT)).unwrap();
    s.players.vitals.god_mode = true;
    s.set_navigation(&w, Some(Arc::clone(nav)));
    let row = (0..w.things.len()).find(|&r| &*w.things.ids[r] == "m").unwrap();
    let who = w.things.handle(row);
    let (mut leapt, mut there) = (false, false);
    for _ in 0..150 {
        s.step(&mut w, &TickInput::default());
        s.step_monster_ai(&mut w);
        leapt |= s.monsters.ai.leaps(who);
        there |= leapt && !s.monsters.ai.leaps(who) && w.things.pos[row].y > to[1] + 40.0;
    }
    let p = &w.things.props[row];
    let count = |v: Option<&fio_json::Value>| v.and_then(|v| v.as_i64()).unwrap_or(0);
    let has = p.get("inventory").and_then(|v| v.as_object()).and_then(|m| m.get("rockets"));
    Went { leapt, there, health: count(p.get("health")), rockets: count(has) }
}

#[test]
fn a_walker_with_a_rocket_gets_up_to_a_ledge() {
    let level = std::fs::read_to_string(format!("{ROOT}/maps/DM_Retro.json")).unwrap();
    let nav = fio_nav::load(Path::new(ROOT), "maps/DM_Retro.json").unwrap().unwrap();
    let nav = Arc::new(nav);
    let mesh = nav.meshes.iter().find(|m| !m.flies()).unwrap();
    let at = |id: &str| mesh.nodes.iter().find(|n| n.id == id).unwrap().pos;
    let drops = mesh.links.iter().filter(|l| l.kind == LinkKind::Drop);
    let ledges: Vec<(P3, P3)> = drops.map(|l| (at(&l.b), at(&l.a))).filter(|(b, t)| (200.0..335.0).contains(&(t[1] - b[1]))).collect();
    let armed = r#","rocket_jumps":100,"inventory":{"gun3":1,"rockets":5}"#;
    let (mut leapt, mut up, mut paid) = (0, 0, 0);
    let mut first = None;
    for &(foot, edge) in &ledges {
        let w = goes(&level, &nav, foot, edge, armed);
        println!("{foot:?} to {edge:?}: leapt {}, there {}, health {}, rockets {}", w.leapt, w.there, w.health, w.rockets);
        leapt += usize::from(w.leapt);
        first = first.or(w.leapt.then_some((foot, edge)));
        up += usize::from(w.there);
        if w.leapt {
            // What a player pays: a rocket, and half its harm.
            assert_eq!(w.rockets, 4);
            assert!((40..=100).contains(&w.health), "{}", w.health);
            paid += usize::from(w.health < 65);
        }
    }
    println!("{leapt} of {} jumped up, {up} there", ledges.len());
    assert!(up >= 8 && up == leapt && paid * 3 >= up * 2, "{up} {leapt} {paid}");
    // Not without a rocket, not unless it does such things.
    let (foot, edge) = first.unwrap();
    for without in [r#","rocket_jumps":100,"inventory":{"gun3":1,"rockets":0}"#, r#","inventory":{"gun3":1,"rockets":5}"#] {
        assert!(!goes(&level, &nav, foot, edge, without).leapt);
    }
    // Nor through a gravity volume between: it would hold a player down, too.
    let (x, y, z) = ((foot[0] + edge[0]) / 2.0, edge[1] + 20.0, (foot[2] + edge[2]) / 2.0);
    let lock = format!(r#""brushes": [{{"id":"lock","pos":[{x},{y},{z}],"size":[900,60,900],"is_gravity_volume":true,"gravity_direction":"down","gravity_strength":8.0}},"#);
    let locked = level.replacen(r#""brushes": ["#, &lock, 1);
    assert_ne!(locked, level);
    assert!(!goes(&locked, &nav, foot, edge, armed).leapt);
}
