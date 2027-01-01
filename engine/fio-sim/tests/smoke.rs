//! Who smokes makes a cloud that hides them (`fio_sim::smoke`): the same for
//! everybody in the match, in a saved game too.

use fio_math::Vec3;
use fio_sim::input::{Action, PlayerInput};
use fio_sim::{together::digest, PlaySession};
use fio_world::World;

fn world() -> World {
    let doc = fio_json::parse(
        r#"{"version":5,"brushes":[{"pos":[0,-8,0],"size":[4096,16,4096],"id":"floor"},{"pos":[150,128,0],"size":[16,256,4096],"id":"wall"}],
        "things":[{"type":"playerstart","pos":[0,48,0],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}}]}"#,
    )
    .unwrap();
    World::from_level(&doc).unwrap()
}

/// A session, a cigarette in hand.
fn begun(w: &mut World) -> PlaySession {
    let mut s = PlaySession::start(w).unwrap();
    s.players[0].arms.give_weapon(3, false);
    s
}

/// So many drags of `seconds` each, and a pause after each.
fn smoke(s: &mut PlaySession, w: &mut World, drags: usize, seconds: usize) {
    for n in 0..drags * (seconds + 2) * 60 {
        let mut i = PlayerInput::default();
        i.actions
            .set(Action::Attack, n % ((seconds + 2) * 60) < seconds * 60);
        s.set_input(0, i);
        s.tick_on(w);
    }
}

#[test]
fn who_smokes_long_enough_is_hidden() {
    let mut w = world();
    let mut s = begun(&mut w);
    (0..90).for_each(|_| s.tick_on(&mut w));
    assert!(s.players[0].arms.smokes(), "{:?}", s.players[0].arms.active);
    let at = s.players[0].body.pos;
    let eye = |x: f32, z: f32| Vec3::new(at.x + x, at.y + 40.0, at.z + z);
    // (They look along -x, and the cloud is in front of them.)
    let (me, far, near) = (eye(0.0, 0.0), eye(-900.0, 0.0), eye(-50.0, 0.0));
    assert!(s.grid.sees(far, me));
    smoke(&mut s, &mut w, 1, 1);
    assert!(s.grid.sees(far, me));
    smoke(&mut s, &mut w, 7, 6);
    let seen = [(far, me), (me, far), (near, me)].map(|(a, b)| s.grid.sees(a, b));
    assert_eq!(seen, [false, false, true], "{me:?} {:?}", s.grid.smoke);
    // It is not solid: what is thrown, heard or shot goes through.
    assert!(s.grid.has_line_of_sight(far, me, true));
    // The wall keeps it in, and it is nowhere else.
    let [cloud] = s.grid.smoke[..] else {
        panic!("{:?}", s.grid.smoke)
    };
    assert!(
        cloud.reach[0][1] < 270.0 && cloud.reach[0][0] > 400.0,
        "{cloud:?}"
    );
    assert!(s.grid.sees(eye(0.0, 1500.0), eye(0.0, 1000.0)));

    // Whoever comes into the match has the same.
    let saved = s.capture_save(&w, "m.json", "2027-01-01T00:00:00");
    let plan = fio_format::savegame::plan(saved, None, "m.json", true).unwrap();
    let mut w2 = world();
    let mut s2 = PlaySession::start(&mut w2).unwrap();
    s2.restore_save(&mut w2, plan);
    assert_eq!(s2.smoke, s.smoke);
    for _ in 0..180 {
        s.tick_on(&mut w);
        s2.tick_on(&mut w2);
    }
    assert_eq!(s2.grid.smoke, s.grid.smoke);

    (0..60 * 240).for_each(|_| s.tick_on(&mut w));
    assert!(s.grid.smoke.is_empty() && s.grid.sees(far, me));
}

#[test]
fn two_machines_have_the_same_smoke() {
    let came_to = || {
        let mut w = world();
        let mut s = begun(&mut w);
        smoke(&mut s, &mut w, 3, 4);
        digest(&s, &w)
    };
    assert!(came_to() == came_to());
}
