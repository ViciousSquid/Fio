//! Mover / door / interaction parity.
//!
//! Replays the scripted input of every trace fixture through `fio-sim` and
//! compares, tick by tick and bit for bit, the mover table's rows (position,
//! progress, direction, spin), the door rows (position, progress, state
//! code, open timer, swing), the HUD prompt, the collected keys and the brush
//! the player stands on with what the Python reference held
//! (`tests/diff/fixtures/movers`, written by `diff/python/emit_mover_fixtures.py`).
//!
//! A map whose player already leaves the reference for a reason outside the
//! mover lane (terrain, portals, props) is compared up to the tick the trace
//! ratchet says the player diverges at.

use fio_diff::{input_of, load_world, workspace_root};
use fio_json::Value;
use fio_physics::Ground;
use fio_sim::session::PlaySession;

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

fn load(path: &std::path::Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    fio_json::parse_bytes(&bytes).ok()
}

fn bits(a: &[f64]) -> Vec<u64> {
    a.iter().map(|v| v.to_bits()).collect()
}

/// The first tick at which the Rust mover state leaves the reference, with
/// what differed.
fn first_divergence(name: &str) -> Result<[Option<(u64, String)>; 2], String> {
    let root = workspace_root();
    let want =
        load(&root.join("tests/diff/fixtures/movers").join(name)).ok_or("no mover fixture")?;
    let trace =
        load(&root.join("tests/diff/fixtures/trace").join(name)).ok_or("no trace fixture")?;
    let map = want.get("map").and_then(Value::as_str).ok_or("no map")?;
    let mut world = load_world(&root.join(map))?;
    let ids = |key: &str| -> Vec<usize> {
        want.get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|v| num(v) as usize).collect())
            .unwrap_or_default()
    };
    let (mover_ids, door_ids) = (ids("movers"), ids("doors"));
    let frames = want
        .get("frames")
        .and_then(Value::as_array)
        .ok_or("no frames")?;
    let inputs = trace
        .get("frames")
        .and_then(Value::as_array)
        .ok_or("no trace frames")?;
    // [the rows, what follows the player (prompt, keys, ground)]
    let mut out: [Option<(u64, String)>; 2] = [None, None];
    if frames.is_empty() {
        return Ok(out);
    }
    let mut session = PlaySession::start(&mut world).ok_or("Rust did not start Play")?;
    fio_diff::rules_of_python(&mut session);
    {
        let table = &session.gameplay.state.movers;
        let rows = |hs: Vec<fio_world::Handle>| -> Vec<usize> {
            hs.into_iter()
                .filter_map(|h| world.brushes.row(h))
                .collect()
        };
        let got_m = rows(table.movers.iter().map(|m| m.handle).collect());
        let got_d = rows(table.doors.iter().map(|d| d.handle).collect());
        if got_m != mover_ids || got_d != door_ids {
            out[0] = Some((
                0,
                format!("rows: movers {got_m:?} / {mover_ids:?}, doors {got_d:?} / {door_ids:?}"),
            ));
            return Ok(out);
        }
    }
    let mut want_m: Vec<Vec<u64>> = vec![Vec::new(); mover_ids.len()];
    let mut want_d: Vec<Vec<u64>> = vec![Vec::new(); door_ids.len()];
    let mut want_hud = (String::new(), None::<String>);
    let mut want_keys: Vec<String> = Vec::new();
    let mut want_ground = -1i64;
    for frame in frames {
        let t = num(frame.get("t").ok_or("frame has no t")?) as u64;
        let input = inputs
            .iter()
            .find(|f| f.get("t").map(num) == Some(t as f64))
            .map(input_of)
            .unwrap_or_default();
        session.step(&mut world, &input);
        for (key, store) in [("m", &mut want_m), ("d", &mut want_d)] {
            for rec in frame
                .get(key)
                .and_then(Value::as_array)
                .map(|a| a.as_slice())
                .unwrap_or(&[])
            {
                let a = rec.as_array().ok_or("bad row")?;
                let vals: Vec<f64> = a[1..]
                    .iter()
                    .map(|v| match v {
                        Value::Bool(b) => f64::from(u8::from(*b)),
                        v => num(v),
                    })
                    .collect();
                store[num(&a[0]) as usize] = bits(&vals);
            }
        }
        if let Some(h) = frame.get("hud").and_then(Value::as_array) {
            want_hud = (
                h[0].as_str().unwrap_or("").to_string(),
                h[1].as_str().map(str::to_string),
            );
        }
        if let Some(k) = frame.get("keys").and_then(Value::as_array) {
            want_keys = k
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
        }
        if let Some(g) = frame.get("ground") {
            want_ground = num(g) as i64;
        }
        let state = &session.gameplay.state;
        for (row, m) in state.movers.movers.iter().enumerate() {
            let got = bits(&[
                m.pos[0],
                m.pos[1],
                m.pos[2],
                m.progress,
                f64::from(u8::from(m.forward)),
                m.rot_angle,
            ]);
            if got != want_m[row] {
                let f = |b: &[u64]| b.iter().map(|v| f64::from_bits(*v)).collect::<Vec<_>>();
                out[0] = Some((
                    t,
                    format!(
                        "mover {row}: rust {:?} python {:?}",
                        f(&got),
                        f(&want_m[row])
                    ),
                ));
                return Ok(out);
            }
        }
        for (row, d) in state.movers.doors.iter().enumerate() {
            let got = bits(&[
                d.pos[0],
                d.pos[1],
                d.pos[2],
                d.progress,
                f64::from(d.code),
                d.open_timer,
                d.swing_now,
                d.swing_side,
            ]);
            if got != want_d[row] {
                let f = |b: &[u64]| b.iter().map(|v| f64::from_bits(*v)).collect::<Vec<_>>();
                out[0] = Some((
                    t,
                    format!(
                        "door {row}: rust {:?} python {:?}",
                        f(&got),
                        f(&want_d[row])
                    ),
                ));
                return Ok(out);
            }
        }
        let hud = (
            session.players.hud.hud_message.clone(),
            session.players.hud.hud_key_name.clone(),
        );
        // The native Rust control intentionally uses RMB for the action
        // that the Python reference labels E. Compare the action and item
        // unchanged, translating only that migrated input label.
        let expected_hud = if want_hud.0 == "[E] Open" {
            ("[RMB] Open".to_string(), want_hud.1.clone())
        } else {
            want_hud.clone()
        };
        if hud != expected_hud {
            out[1].get_or_insert((t, format!("hud: rust {hud:?} python {want_hud:?}")));
        }
        let keys: Vec<String> = session.players.keys.iter().cloned().collect();
        if keys != want_keys {
            out[1].get_or_insert((t, format!("keys: rust {keys:?} python {want_keys:?}")));
        }
        let ground = match session.players.body.ground_object {
            None => -1,
            Some(Ground::Terrain | Ground::Body(_)) => -2,
            Some(Ground::Brush(h)) => world.brushes.row(h).map_or(-2, |r| r as i64),
        };
        if ground != want_ground {
            out[1].get_or_insert((t, format!("ground: rust {ground} python {want_ground}")));
        }
    }
    Ok(out)
}

/// The tick the trace ratchet says the player leaves the reference at.
fn player_reach(map: &str) -> u64 {
    let ratchet = load(&workspace_root().join("tests/diff/trace_parity.json"));
    let v = ratchet
        .as_ref()
        .and_then(|r| r.get(map))
        .and_then(|m| m.get("player_pos"));
    match v {
        Some(v) if v.as_str() == Some("same") => u64::MAX,
        Some(v) => v.as_f64().map_or(0, |f| f as u64),
        None => 0,
    }
}

#[test]
fn mover_and_door_rows_match_the_reference() {
    let dir = workspace_root().join("tests/diff/fixtures/movers");
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.ends_with(".json"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    if names.is_empty() {
        eprintln!("skipped: no mover fixtures (run diff/python/emit_mover_fixtures.py)");
        return;
    }
    let mut failures = Vec::new();
    for name in names {
        let map = format!("maps/{name}");
        let reach = player_reach(&map);
        match first_divergence(&name) {
            Err(e) => failures.push(format!("{name}: {e}")),
            Ok([rows, follows]) => {
                // Rows answer up to the tick the player leaves the reference
                // at; what follows the player (and the prompt, which pickups
                // also write) only on a map whose player never does.
                for (what, found, limit) in [
                    ("rows", rows, reach),
                    (
                        "prompt / keys / ground",
                        follows,
                        if reach == u64::MAX { reach } else { 0 },
                    ),
                ] {
                    match found {
                        None => eprintln!("{name}: {what} same"),
                        Some((t, why)) => {
                            eprintln!("{name}: {what} differ at tick {t}: {why}");
                            if t < limit {
                                failures.push(format!("{name}: tick {t}: {why}"));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
