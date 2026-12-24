//! A player standing on a turning brush turns with it (owner, 2026-12-16;
//! a deliberate deviation from Python, which only carries a rider by how
//! far the brush's centre moved): their position stays on the same spot of
//! the brush, and their view yaw advances by the spin.

use fio_diff::load_world_doc;
use fio_physics::{Ground, MoverRuntime};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;

const MAP: &str = r#"{"version": 1, "brushes": [
    {"id": "floor", "name": "Floor", "pos": [0.0, -8.0, 0.0], "size": [1024.0, 16.0, 1024.0]},
    {"id": "table", "name": "Turntable", "pos": [0.0, 8.0, 0.0], "size": [256.0, 16.0, 256.0],
     "is_mover": true, "start_on": true, "rotate": true, "speed": 45.0, "distance": 0.0}],
  "things": [{"type": "playerstart", "pos": [64.0, 66.0, 16.0],
    "properties": {"type": "playerstart", "name": "Start", "angle": 0.0, "primary": true, "id": "start"}}]}"#;

#[test]
fn a_player_on_a_turntable_turns_with_it() {
    let doc = fio_json::parse(MAP).unwrap();
    let mut world = load_world_doc(&doc).unwrap();
    let mut s = PlaySession::start(&mut world).expect("Play starts");
    let table = world.brushes.handle(1);
    // Settle onto the turntable.
    for _ in 0..30 {
        s.step(&mut world, &TickInput::default());
    }
    assert_eq!(
        s.players.body.ground_object,
        Some(Ground::Brush(table)),
        "the player stands on the turntable"
    );
    let rt = |s: &PlaySession| {
        s.gameplay
            .state
            .movers
            .runtime(table)
            .expect("the turntable turns")
    };
    let (r0, p0, yaw0) = (rt(&s), s.players.body.pos, s.players.body.angle);
    for _ in 0..120 {
        s.step(&mut world, &TickInput::default());
    }
    let (r1, p1, yaw1) = (rt(&s), s.players.body.pos, s.players.body.angle);
    assert_eq!(
        s.players.body.ground_object,
        Some(Ground::Brush(table)),
        "still on it"
    );
    let turned = r1.angle - r0.angle;
    assert!(turned.abs() > 30.0, "two seconds at 45 deg/s: {turned}");
    // Where the spot the player stood on has been carried to.
    let c = r1.centre;
    let t = fio_geometry::placement::rotation_matrix(r1.axis, turned).unwrap();
    let d = [
        f64::from(p0.x) - c[0],
        f64::from(p0.y) - c[1],
        f64::from(p0.z) - c[2],
    ];
    let want = [0, 1, 2].map(|i| c[i] + t[i][0] * d[0] + t[i][1] * d[1] + t[i][2] * d[2]);
    let got = [f64::from(p1.x), f64::from(p1.y), f64::from(p1.z)];
    for i in 0..3 {
        assert!(
            (got[i] - want[i]).abs() < 0.05,
            "position {got:?} want {want:?}"
        );
    }
    let len = (r1.axis[0].powi(2) + r1.axis[1].powi(2) + r1.axis[2].powi(2)).sqrt();
    let want_yaw = yaw0 + turned.to_radians() * r1.axis[1] / len;
    assert!((yaw1 - want_yaw).abs() < 1e-9, "yaw {yaw1} want {want_yaw}");
    assert!((yaw1 - yaw0).abs() > 0.5, "the view turned");
}
