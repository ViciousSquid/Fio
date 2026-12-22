//! Brush groups in Play (`engine/logic_groups.py`): every grouped brush's
//! centre and spin, every grouped thing's position, the player (riding a
//! group) and what it stands on, tick by tick and bit for bit against the
//! Python reference (`diff/fixtures/groups`, written by
//! `diff/python/emit_group_fixtures.py`): a test map with a mover carrying
//! a step the player stands on, a rail and a lamp, a spinner with an arm, a
//! swinging door with glass and a sliding door with a trim; and the lifts
//! of `Elevator_Test` and `Lift_1970s_Test` called with the player inside.
//! With them the collision of the models a group carries or Rotate turns
//! (`CarriedModels`: aabb, sized and Mesh proxies, about authored axes),
//! and the player riding a turning desk.

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_physics::Ground;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .map(|a| a.iter().map(num).collect())
        .unwrap_or_default()
}

/// The id of the brush or thing called `name` (the console's
/// `find_entity_by_name`: brushes first).
fn id_of(world: &World, name: &str) -> String {
    let s = |m: &fio_json::Map, k: &str| m.get(k).and_then(Value::as_str).map(str::to_string);
    for rec in &world.brushes.records {
        if s(rec, "name").as_deref() == Some(name) {
            return s(rec, "id").unwrap_or_default();
        }
    }
    for p in &world.things.props {
        if s(p, "name").as_deref() == Some(name) {
            return s(p, "id").unwrap_or_default();
        }
    }
    String::new()
}

/// The first tick at which Rust leaves the reference, with what differed.
fn first_divergence(case: &str) -> Result<Option<(u64, String)>, String> {
    let root = workspace_root();
    let path = root
        .join("diff/fixtures/groups")
        .join(format!("{case}.json"));
    let want = fio_json::parse_bytes(&std::fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{e:?}"))?;
    let map = want.get("map").and_then(Value::as_str).ok_or("no map")?;
    let mut world = load_world(&root.join("..").join(map))?;
    let mut s = PlaySession::start(&mut world).ok_or("Rust did not start Play")?;
    if let Some(p) = want.get("player").filter(|v| !v.is_null()) {
        let p = floats(p);
        s.players.body.pos = fio_math::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        s.players.body.velocity = fio_math::Vec3::new(0.0, 0.0, 0.0);
    }
    let fires: Vec<(u64, String, String, String)> = want
        .get("fires")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_array)
                .map(|f| {
                    let t = |i: usize| f[i].as_str().unwrap_or("").to_string();
                    (num(&f[0]) as u64, t(1), t(2), t(3))
                })
                .collect()
        })
        .unwrap_or_default();
    let ids = |k: &str| -> Vec<usize> {
        floats(want.get(k).unwrap_or(&Value::Null))
            .into_iter()
            .map(|v| v as usize)
            .collect()
    };
    let (brushes, things) = (ids("brushes"), ids("things"));
    let mut want_b: Vec<Vec<u64>> = vec![Vec::new(); world.brushes.len()];
    let mut want_e: Vec<Vec<u64>> = vec![Vec::new(); world.things.len()];
    let mut want_m: std::collections::BTreeMap<usize, Vec<u64>> = Default::default();
    let mut want_p: Vec<u64> = Vec::new();
    let mut want_ground = -1i64;
    let bits = |a: &[f64]| a.iter().map(|v| v.to_bits()).collect::<Vec<u64>>();
    for frame in want
        .get("frames")
        .and_then(Value::as_array)
        .ok_or("no frames")?
    {
        let t = num(frame.get("t").ok_or("no t")?) as u64;
        for (_, name, input, param) in fires.iter().filter(|f| f.0 == t) {
            let id = id_of(&world, name);
            s.fire_input_to(&mut world, name, &id, input, param);
        }
        s.step(&mut world, &TickInput::default());
        for (key, store) in [("b", &mut want_b), ("e", &mut want_e)] {
            for rec in frame
                .get(key)
                .and_then(Value::as_array)
                .map(|a| a.as_slice())
                .unwrap_or(&[])
            {
                let a = floats(rec);
                store[a[0] as usize] = bits(&a[1..]);
            }
        }
        for rec in frame
            .get("m")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[])
        {
            let a = floats(rec);
            want_m.insert(a[0] as usize, bits(&a[1..]));
        }
        if let Some(p) = frame.get("p") {
            want_p = bits(&floats(p));
        }
        if let Some(g) = frame.get("ground") {
            want_ground = num(g) as i64;
        }
        let table = &s.gameplay.state.movers;
        for &i in &brushes {
            let h = world.brushes.handle(i);
            let c = table.position_of(h).unwrap_or_else(|| {
                let b = fio_geometry::placement::authored_box(
                    &world.brushes.records[i],
                    &fio_geometry::brush::Solve,
                );
                [b[0], b[1], b[2]]
            });
            use fio_physics::MoverRuntime;
            let angle = table
                .runtime(h)
                .filter(|r| r.angle != 0.0)
                .map_or(0.0, |r| r.angle);
            let got = bits(&[c[0], c[1], c[2], angle]);
            if got != want_b[i] {
                let f = |b: &[u64]| b.iter().map(|v| f64::from_bits(*v)).collect::<Vec<_>>();
                return Ok(Some((
                    t,
                    format!("brush {i}: rust {:?} python {:?}", f(&got), f(&want_b[i])),
                )));
            }
        }
        for &i in &things {
            let p = world.things.pos[i];
            let got = bits(&[p.x, p.y, p.z]);
            if got != want_e[i] {
                return Ok(Some((
                    t,
                    format!(
                        "thing {i}: rust {:?} python {:?}",
                        [p.x, p.y, p.z],
                        want_e[i]
                            .iter()
                            .map(|v| f64::from_bits(*v))
                            .collect::<Vec<_>>()
                    ),
                )));
            }
        }
        // Each carried or turning model's collision proxy: where the
        // resolver places it (none while it is where it was built).
        let mut got_m = std::collections::BTreeMap::new();
        for item in &s.gameplay.state.groups.models.items {
            use fio_physics::MoverRuntime;
            let Some(i) = world.things.row(item.thing) else {
                continue;
            };
            let got = table.runtime(item.handle).map_or_else(Vec::new, |r| {
                bits(&[
                    r.centre[0],
                    r.centre[1],
                    r.centre[2],
                    r.axis[0],
                    r.axis[1],
                    r.axis[2],
                    r.angle,
                ])
            });
            got_m.insert(i, got);
        }
        if got_m != want_m {
            let f = |m: &std::collections::BTreeMap<usize, Vec<u64>>| {
                m.iter()
                    .map(|(k, b)| (*k, b.iter().map(|v| f64::from_bits(*v)).collect::<Vec<_>>()))
                    .collect::<Vec<_>>()
            };
            return Ok(Some((
                t,
                format!(
                    "carried models: rust {:?} python {:?}",
                    f(&got_m),
                    f(&want_m)
                ),
            )));
        }
        let p = s.players.body.pos;
        let got = bits(&[f64::from(p.x), f64::from(p.y), f64::from(p.z)]);
        if got != want_p {
            return Ok(Some((
                t,
                format!(
                    "player: rust {p:?} python {:?}",
                    want_p
                        .iter()
                        .map(|v| f64::from_bits(*v))
                        .collect::<Vec<_>>()
                ),
            )));
        }
        let ground = match s.players.body.ground_object {
            None => -1,
            Some(Ground::Terrain | Ground::Body(_)) => -2,
            Some(Ground::Brush(h)) => world.brushes.row(h).map_or(-2, |r| r as i64),
        };
        if ground != want_ground {
            return Ok(Some((
                t,
                format!("ground: rust {ground} python {want_ground}"),
            )));
        }
    }
    // Stop: the followers are plain brushes again, as authored.
    let before = load_world(&root.join("..").join(map))?.to_level();
    s.stop(&mut world);
    if world.to_level() != before {
        return Ok(Some((
            u64::MAX,
            "the world after Stop is not the authored one".into(),
        )));
    }
    Ok(None)
}

fn check(case: &str) {
    match first_divergence(case) {
        Ok(None) => {}
        Ok(Some((t, what))) => panic!("{case}: tick {t}: {what}"),
        Err(e) => panic!("{case}: {e}"),
    }
}

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn a_test_map_s_groups_ride_their_movers_and_doors() {
    check("brush_groups");
}

#[test]
fn lift_1970s_test_s_car_rides_its_floor() {
    check("Lift_1970s_Test");
}

#[test]
fn elevator_test_s_car_rides_its_floor() {
    check("Elevator_Test");
}

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn the_player_rides_a_turning_model() {
    check("brush_groups_turner");
}
