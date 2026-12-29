//! Whoever collects something is heard, and so is what comes back (Rust
//! only).

use fio_sim::input::TickInput;
use fio_sim::session::{PlaySession, TICK_DT};
use fio_sim::sounds::{
    SoundRequest, COLLECT_RADIUS, COLLECT_SOUND, COLLECT_WEAPON_SOUND, SPAWN_SOUND,
};
use fio_world::World;

fn play(kind: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}],"things":[
        {{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"Start","primary":true,"angle":90}}}},
        {{"type":"prop_physics","pos":[600,40,0],"properties":{{"id":"it","name":"it","render_mode":"billboard","physics_enabled":false,"collect_enabled":true,"collect_activation":"walk_over","collect_type":"{kind}","collect_item":"gun2","collect_respawns":true,"collect_respawn_time":1}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    (w, s)
}

/// The sounds of so many ticks: which, from where along x and how far.
fn heard(s: &mut PlaySession, w: &mut World, seconds: f64) -> Vec<(String, f64, Option<f64>)> {
    s.gameplay.state.sounds.clear();
    for _ in 0..(seconds / TICK_DT).round() as usize {
        s.step(w, &TickInput::default());
    }
    let all = std::mem::take(&mut s.gameplay.state.sounds);
    let play = |r: SoundRequest| match r {
        SoundRequest::Play(p) => Some((p.file.to_string(), p.position?[0], p.radius)),
        _ => None,
    };
    all.into_iter().filter_map(play).collect()
}

#[test]
fn who_collects_is_heard_and_so_is_what_comes_back() {
    let (mut w, mut s) = play("ammo");
    assert_eq!(heard(&mut s, &mut w, 0.2), []);
    // From where they are, not from where it lay; monsters hear it too.
    s.players[0].body.pos.x = 580.0;
    let took = heard(&mut s, &mut w, 0.1);
    assert_eq!(
        took,
        [(COLLECT_SOUND.to_string(), 580.0, Some(COLLECT_RADIUS))]
    );
    assert_eq!(s.monsters.combat.noise.events.len(), 1);
    assert_eq!(s.monsters.combat.noise.events[0].source, "pickup");
    s.players[0].body.pos.x = 0.0;
    let back = heard(&mut s, &mut w, 1.5);
    assert_eq!(back, [(SPAWN_SOUND.to_string(), 600.0, None)]);
    s.stop(&mut w);
}

#[test]
fn what_one_cannot_use_or_only_flies_past_makes_no_sound() {
    let (mut w, mut s) = play("sml_health");
    // As much as one can have.
    s.players[0].vitals.health = 125.0;
    s.players[0].body.pos.x = 600.0;
    assert_eq!(heard(&mut s, &mut w, 0.2), []);
    // Who only looks on collects nothing.
    s.players[0].vitals.health = 50.0;
    (
        s.players[0].vitals.notarget,
        s.players[0].body.physics_enabled,
    ) = (true, false);
    assert_eq!(heard(&mut s, &mut w, 0.2), []);
    assert_eq!(s.players[0].vitals.health, 50.0);
    s.stop(&mut w);
}

#[test]
fn a_weapon_has_a_sound_of_its_own() {
    let (mut w, mut s) = play("item");
    s.players[0].body.pos.x = 600.0;
    let took = heard(&mut s, &mut w, 0.1);
    let all = [(
        COLLECT_WEAPON_SOUND.to_string(),
        600.0,
        Some(COLLECT_RADIUS),
    )];
    assert_eq!(took, all);
    s.stop(&mut w);
}
