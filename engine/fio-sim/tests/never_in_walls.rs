//! Whatever moves against the player, a door that swings or slides, a wall
//! that closes in, a press from above, the player is never put into a wall,
//! nor through the floor.

use fio_sim::input::{Action, PlayerInput};
use fio_sim::session::PlaySession;
use fio_world::World;

/// A brush from its least corner to its greatest.
fn brush(id: &str, lo: [f64; 3], hi: [f64; 3], more: &str) -> String {
    let [x, y, z] = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
    let [w, h, d] = [0, 1, 2].map(|k| hi[k] - lo[k]);
    format!(
        r#"{{"id":"{id}","name":"{id}","pos":[{x:?},{y:?},{z:?}],"size":[{w:?},{h:?},{d:?}]{more}}}"#
    )
}

/// A solid that stays: least and greatest corner.
type Still = ([f64; 3], [f64; 3]);

const FLOOR: Still = ([-3000.0, -16.0, -3000.0], [3000.0, 0.0, 3000.0]);

struct Case {
    still: Vec<Still>,
    moving: Vec<String>,
    from: [f64; 3],
    angle: f64,
    sprint: bool,
    /// Walks (else stands).
    walks: bool,
    ticks: usize,
    /// Told so at the outset.
    tell: Option<(&'static str, &'static str)>,
}

/// The worst the player was in a still solid, or below the floor, and where
/// they ended.
fn worst(c: &Case) -> (f64, String, [f64; 3]) {
    let mut b: Vec<String> = c
        .still
        .iter()
        .enumerate()
        .map(|(i, s)| brush(&format!("s{i}"), s.0, s.1, ""))
        .collect();
    b.extend(c.moving.iter().cloned());
    let [x, y, z] = c.from;
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{{"type":"playerstart","pos":[{x:?},{y:?},{z:?}],"properties":{{"name":"Start","id":"start","primary":true,"angle":{:?}}}}}]}}"#,
        b.join(","),
        c.angle
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    if let Some((id, input)) = c.tell {
        s.fire_input(&mut w, id, input, "");
    }
    let (mut worst, mut told) = (0.0f64, String::new());
    for t in 0..c.ticks {
        let mut p = PlayerInput {
            move_z: f64::from(u8::from(c.walks)),
            ..Default::default()
        };
        p.actions.set(Action::Sprint, c.sprint);
        s.set_input(0, p);
        s.tick_on(&mut w);
        let body = &s.players.body;
        let (at, half) = (
            body.pos.to_array().map(f64::from),
            body.half.to_array().map(f64::from),
        );
        for (lo, hi) in &c.still {
            let depth = (0..3)
                .map(|k| (at[k] + half[k] - lo[k]).min(hi[k] - at[k] + half[k]))
                .fold(f64::MAX, f64::min);
            if depth > worst {
                worst = depth;
                told = format!("tick {t}: {depth:.2} into {lo:?}..{hi:?} at {at:.1?}");
            }
        }
        let below = half[1] - at[1];
        if below > worst {
            worst = below;
            told = format!("tick {t}: {below:.1} below the floor at {at:.1?}");
        }
    }
    let at = s.players.body.pos.to_array().map(f64::from);
    (worst, told, at)
}

/// How far into something a resting contact may be.
const TOUCH: f64 = 0.3;

fn check(cases: Vec<(String, Case)>) -> Vec<[f64; 3]> {
    let mut bad = Vec::new();
    let n = cases.len();
    let mut ends = Vec::new();
    for (name, c) in cases {
        let (worst, told, at) = worst(&c);
        ends.push(at);
        if worst > TOUCH {
            bad.push(format!("{name}: {told}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {n}:\n{}",
        bad.len(),
        bad[..bad.len().min(20)].join("\n")
    );
    ends
}

/// A wall across with a doorway `wide` in it, and past it a passage as wide.
fn doorway(wide: f64) -> Vec<Still> {
    let h = wide / 2.0;
    vec![
        FLOOR,
        ([-600.0, 0.0, -8.0], [-h, 200.0, 8.0]),
        ([h, 0.0, -8.0], [600.0, 200.0, 8.0]),
        ([-h, 140.0, -8.0], [h, 200.0, 8.0]),
    ]
}

/// A leaf that swings, walked at along every line that fits.
#[test]
fn a_door_that_swings() {
    let mut cases = Vec::new();
    for wide in [56.0, 72.0, 100.0] {
        for speed in [60.0, 130.0, 300.0, 600.0] {
            for hinge in ["min", "max"] {
                for sprint in [false, true] {
                    for passage in [false, true] {
                        let free = wide / 2.0 - 25.5;
                        for off in [-free, 0.0, free] {
                            let mut still = doorway(wide);
                            if passage {
                                let h = wide / 2.0 + 3.0;
                                still.push(([-h - 16.0, 0.0, 8.0], [-h, 200.0, 400.0]));
                                still.push(([h, 0.0, 8.0], [h + 16.0, 200.0, 400.0]));
                            }
                            let more = format!(
                                r#","is_door":true,"door_mode":"swing","door_hinge":"{hinge}","door_swing_angle":95,"door_swing_side":"away","door_speed":{speed},"open_time":1.2,"door_auto_open":true"#
                            );
                            let h = wide / 2.0 - 0.6;
                            for (angle, z) in [(270.0, -220.0), (90.0, 220.0)] {
                                let leaf = brush("leaf", [-h, 0.4, -2.0], [h, 139.4, 2.0], &more);
                                cases.push((
                                    format!("{wide} wide, {speed} fast, {hinge}, sprint {sprint}, passage {passage}, off {off}, {angle}"),
                                    Case { still: still.clone(), moving: vec![leaf], from: [off, 52.0, z], angle, sprint, walks: true, ticks: 300, tell: None },
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    let names: Vec<(String, f64)> = cases.iter().map(|(n, c)| (n.clone(), c.from[2])).collect();
    let stuck: Vec<String> = check(cases)
        .iter()
        .zip(names)
        .filter(|(end, (_, from))| end[2] * from.signum() > -20.0)
        .map(|(end, (name, _))| format!("{name}: {end:.0?}"))
        .collect();
    assert!(
        stuck.is_empty(),
        "{} did not get through:\n{}",
        stuck.len(),
        stuck[..stuck.len().min(20)].join("\n")
    );
}

/// A door that slides shut on the player in the doorway, from the side and
/// from above.
#[test]
fn a_door_that_slides() {
    let mut cases = Vec::new();
    for (way, speed) in [
        ("east", 60.0),
        ("west", 200.0),
        ("up", 100.0),
        ("up", 600.0),
        ("down", 200.0),
    ] {
        for off in [-10.0, 0.0, 10.0] {
            for walks in [false, true] {
                let more = format!(
                    r#","is_door":true,"door_direction":"{way}","door_speed":{speed},"door_distance":80,"open_time":0.6,"door_auto_open":true"#
                );
                let door = brush("door", [-36.0, 0.4, -4.0], [36.0, 139.4, 4.0], &more);
                for z in [-60.0, -29.5] {
                    cases.push((
                        format!("{way} {speed} off {off} walks {walks} from {z}"),
                        Case {
                            still: doorway(72.0),
                            moving: vec![door.clone()],
                            from: [off, 52.0, z],
                            angle: 270.0,
                            sprint: false,
                            walks,
                            ticks: 300,
                            tell: None,
                        },
                    ));
                }
            }
        }
    }
    check(cases);
}

/// Walls, beams and presses that close on the player against a wall, a
/// corner, the floor.
#[test]
fn a_wall_that_closes_in() {
    let mut cases = Vec::new();
    let corner = vec![
        FLOOR,
        ([100.0, 0.0, -600.0], [116.0, 300.0, 600.0]),
        ([-600.0, 0.0, 100.0], [600.0, 300.0, 116.0]),
    ];
    let shapes = [
        ("wall", 0.4, 200.0),
        ("beam", 40.0, 60.0),
        ("low", 0.4, 12.0),
        ("table", 0.4, 60.0),
        ("high", 80.0, 200.0),
    ];
    for (shape, y0, y1) in shapes {
        for speed in [40.0, 200.0, 900.0] {
            for dir in [[1, 0, 0], [0, 0, 1]] {
                for walks in [false, true] {
                    for at in [[70.0, 52.0, 0.0], [0.0, 52.0, 70.0], [70.0, 52.0, 70.0]] {
                        let more = format!(
                            r#","is_mover":true,"speed":{speed},"distance":300,"direction":[{},{},{}]"#,
                            dir[0], dir[1], dir[2]
                        );
                        let (lo, hi) = if dir[0] == 1 {
                            ([-240.0, y0, -300.0], [-200.0, y1, 99.0])
                        } else {
                            ([-300.0, y0, -240.0], [99.0, y1, -200.0])
                        };
                        cases.push((
                            format!("{shape} {speed} {dir:?} walks {walks} at {at:?}"),
                            Case {
                                still: corner.clone(),
                                moving: vec![brush("press", lo, hi, &more)],
                                from: at,
                                angle: 180.0,
                                sprint: false,
                                walks,
                                ticks: 420,
                                tell: Some(("press", "Open")),
                            },
                        ));
                    }
                }
            }
        }
    }
    for speed in [40.0, 200.0, 900.0] {
        for off in [0.0, 60.0, 74.0] {
            let more =
                format!(r#","is_mover":true,"speed":{speed},"distance":290,"direction":[0,-1,0]"#);
            let press = brush("press", [-60.0, 300.0, -60.0], [60.0, 340.0, 60.0], &more);
            cases.push((
                format!("from above {speed} off {off}"),
                Case {
                    still: corner.clone(),
                    moving: vec![press],
                    from: [off, 52.0, 0.0],
                    angle: 180.0,
                    sprint: false,
                    walks: false,
                    ticks: 420,
                    tell: Some(("press", "Open")),
                },
            ));
        }
    }
    check(cases);
}

/// What did work goes on working: a lift carries, fast ones too, and a door
/// lets the player through.
#[test]
fn a_lift_still_carries_and_a_door_lets_through() {
    for speed in [60.0, 400.0, 1500.0] {
        let more =
            format!(r#","is_mover":true,"speed":{speed},"distance":300,"direction":[0,1,0]"#);
        let lift = brush("lift", [-60.0, 0.2, -60.0], [60.0, 8.2, 60.0], &more);
        let c = Case {
            still: vec![FLOOR],
            moving: vec![lift],
            from: [0.0, 60.0, 0.0],
            angle: 180.0,
            sprint: false,
            walks: false,
            ticks: 3 + (300.0 / speed * 60.0) as usize,
            tell: Some(("lift", "Open")),
        };
        let at = worst(&c).2;
        assert!(at[1] > 270.0, "speed {speed}: left at {at:?}");
    }
    let more = r#","is_door":true,"door_mode":"swing","door_hinge":"min","door_swing_angle":95,"door_swing_side":"away","door_speed":300,"open_time":1.2,"door_auto_open":true"#;
    let leaf = brush("leaf", [-35.4, 0.4, -2.0], [35.4, 139.4, 2.0], more);
    let c = Case {
        still: doorway(72.0),
        moving: vec![leaf],
        from: [0.0, 52.0, -220.0],
        angle: 270.0,
        sprint: false,
        walks: true,
        ticks: 300,
        tell: None,
    };
    let at = worst(&c).2;
    assert!(at[2] > 100.0, "not through: {at:?}");
}
