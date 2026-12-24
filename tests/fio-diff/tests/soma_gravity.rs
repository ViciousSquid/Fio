//! Soma's bodies under gravity volumes against the Python reference,
//! function by function: `_ask_gravity`, the gravity block of
//! `_fixed_step` (`ask_step`: `_gravity_live`, the bodies that must ask,
//! `_own_gravity()` -- `rigid.step`'s `gravity_vec`) and
//! `_wake_in_volumes` (with `_pull_turns` and `_release`'s NumPy draws)
//! (`fio_physics::soma::gravity`).
//!
//! Records written by `diff/python/emit_soma_after_fixtures.py`
//! (`tests/diff/fixtures/soma_after/<map>.json`; the volumes are in
//! `maps/gravity_test.json` and `tests/diff/maps/soma_gravity_switch.json`): the
//! rows and each volume's live state as Python had them, then what the
//! call left. Compared bit for bit (`-0.0 == 0.0`); the report names each
//! map's first divergence.

mod soma_rows;

use fio_json::Value;
use soma_rows::*;

const GRAV: [&str; 5] = ["g", "known", "grace", "glo", "ghi"];

fn check(fx: &mut Fixture, name: &str, rec: &Value) -> Option<String> {
    let inp = rec.get("in").unwrap();
    let out = rec.get("out").unwrap();
    let mut s = soma_of(rec, inp);
    let grid = &fx.session.grid;
    let gv = &mut fx.session.gameplay.state.gravity;
    if let Err(e) = set_field(&mut s, gv, inp) {
        return Some(e);
    }
    let gv = &fx.session.gameplay.state.gravity;
    match name {
        "ask_gravity" => {
            let index = rows_of(inp.get("index").unwrap());
            s.ask_gravity(grid, gv, &index, f(inp.get("dt").unwrap()));
            diff_cols(&s, out, &GRAV)
        }
        "ask_step" => {
            s.ask_step_gravity(grid, Some(gv), f(inp.get("dt").unwrap()));
            if let Some(d) = diff_cols(&s, out, &GRAV) {
                return Some(d);
            }
            let want = out.get("own_g").and_then(Value::as_array);
            if s.own_g_on != want.is_some() {
                return Some(format!("own_g on {}, Python {}", s.own_g_on, want.is_some()));
            }
            for (i, g) in want.into_iter().flatten().enumerate() {
                if !same_n(&s.own_g[i], &arr::<3>(g)) {
                    return Some(format!("own_g[{i}]: {:?}, Python {:?}", s.own_g[i], arr::<3>(g)));
                }
            }
            None
        }
        "wake_in_volumes" => {
            s.volume_downs = list(inp.get("downs").unwrap())
                .iter()
                .map(|d| {
                    let d = list(d);
                    (volume_handle(gv, d[0].as_str().unwrap()), arr::<3>(&d[1]))
                })
                .collect();
            let volumes: Vec<_> = list(inp.get("volumes").unwrap())
                .iter()
                .map(|v| volume_handle(gv, v.as_str().unwrap()))
                .collect();
            s.wake_in_volumes(grid, gv, &volumes);
            if let Some(d) = diff_cols(&s, out, &["known", "grace", "w", "v", "still", "awake", "quiet", "support"]) {
                return Some(d);
            }
            let got: Vec<(String, [f64; 3])> = s.volume_downs.iter().map(|(h, d)| (volume_name(gv, *h), *d)).collect();
            let want: Vec<(String, [f64; 3])> = list(out.get("downs").unwrap())
                .iter()
                .map(|d| {
                    let d = list(d);
                    (d[0].as_str().unwrap().to_string(), arr::<3>(&d[1]))
                })
                .collect();
            if got.len() != want.len() || got.iter().zip(&want).any(|(a, b)| a.0 != b.0 || !same_n(&a.1, &b.1)) {
                return Some(format!("volume pulls {got:?}, Python {want:?}"));
            }
            None
        }
        other => panic!("{other}"),
    }
}

#[test]
fn soma_gravity_matches_python() {
    if fixtures().is_empty() {
        eprintln!("skipped: no fixtures (run diff/python/emit_soma_after_fixtures.py)");
        return;
    }
    let (count, report) = run(&["ask_gravity", "ask_step", "wake_in_volumes"], check);
    eprintln!("{count} records");
    assert!(report.is_empty(), "{} maps diverge:\n{}", report.len(), report.join("\n"));
}
