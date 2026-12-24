//! Soma around its solver against the Python reference, function by
//! function: `_recover`, `_stop_lost`, `_limit_speed`, `_refresh_carried`,
//! `_after_step` (with `_impacts`, the rest and impact listeners and the
//! events `drain_events` hands out) and `render_poses`
//! (`fio_physics::soma::after`).
//!
//! `diff/python/emit_soma_after_fixtures.py` runs whole Play sessions
//! (`tests/diff/maps/soma_*.json`, `maps/gravity_test.json`) and records, each
//! time Python calls one of them, the rows it reads and what it left
//! (`tests/diff/fixtures/soma_after/<map>.json`). Each record is loaded into a
//! fresh Soma (the session gives the grid and the gravity volumes), the
//! Rust function called, and everything compared bit for bit (`-0.0 ==
//! 0.0`); the report names each map's first divergence.

mod soma_rows;

use fio_json::Value;
use fio_physics::rigid::bodies::Contacts;
use fio_physics::soma::after::{Event, Notice};
use soma_rows::*;

fn opt_row(v: &Value) -> Option<usize> {
    (!v.is_null()).then(|| f(v) as usize)
}

fn contacts_of(v: &Value) -> Option<Contacts> {
    if v.is_null() {
        return None;
    }
    let mut c = Contacts::default();
    let body = list(v.get("body").unwrap());
    let other = list(v.get("other").unwrap());
    let normal = list(v.get("normal").unwrap());
    let speed = list(v.get("speed").unwrap());
    for k in 0..body.len() {
        c.push(
            f(&body[k]) as usize,
            f(&other[k]) as i64,
            [0.0; 3],
            arr(&normal[k]),
            0.0,
        );
        c.speed[k] = f(&speed[k]);
    }
    Some(c)
}

fn event_of(e: &Value) -> Event {
    let e = list(e);
    let row = f(&e[1]) as usize;
    match e[0].as_str().unwrap() {
        "contact" => Event::Contact {
            row,
            other: opt_row(&e[2]),
            axis: f(&e[3]) as usize,
            speed: f(&e[4]),
            normal: arr(&e[5]),
        },
        "landed" => Event::Landed {
            row,
            speed: f(&e[2]),
        },
        "toppled" => Event::Toppled {
            row,
            axis: f(&e[2]) as usize,
            sign: f(&e[3]),
        },
        _ => Event::Rest { row },
    }
}

fn notice_of(n: &Value) -> Notice {
    let n = list(n);
    let row = f(&n[1]) as usize;
    match n[0].as_str().unwrap() {
        "restcb" => Notice::RestCallback { row },
        "rest" => Notice::Rest {
            row,
            listener: f(&n[2]) as u32,
        },
        _ => Notice::Impact {
            row,
            listener: f(&n[2]) as u32,
            speed: f(&n[3]),
            other: opt_row(&n[4]),
        },
    }
}

fn same_event(a: &Event, b: &Event) -> bool {
    match (a, b) {
        (
            Event::Contact {
                row,
                other,
                axis,
                speed,
                normal,
            },
            Event::Contact {
                row: r2,
                other: o2,
                axis: a2,
                speed: s2,
                normal: n2,
            },
        ) => row == r2 && other == o2 && axis == a2 && same(*speed, *s2) && same_n(normal, n2),
        (Event::Landed { row, speed }, Event::Landed { row: r2, speed: s2 }) => {
            row == r2 && same(*speed, *s2)
        }
        _ => a == b,
    }
}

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
    let mut writes = Vec::new();
    match name {
        "recover" => {
            let ok = intact(inp);
            s.recover(grid, Some(gv), |i| ok[i], &mut writes);
            diff_cols(
                &s,
                out,
                &[
                    "x", "awake", "quiet", "support", "still", "origin", "spos", "sturn", "g",
                    "known", "grace", "glo", "ghi",
                ],
            )
            .or_else(|| diff_recover_prev(&s, out))
            .or_else(|| diff_writes(&writes, out))
        }
        "stop_lost" => {
            let mut moving = rows_of(inp.get("moving").unwrap());
            s.stop_lost(&mut moving);
            let want = rows_of(out.get("moving").unwrap());
            if moving != want {
                return Some(format!("moving {moving:?}, Python {want:?}"));
            }
            diff_cols(&s, out, &["v", "w", "q", "awake", "moves"])
        }
        "limit_speed" => {
            s.limit_speed(&rows_of(inp.get("moving").unwrap()));
            diff_cols(&s, out, &["v", "w"])
        }
        "refresh_carried" => {
            let place = list(inp.get("place").unwrap());
            let at = |i: usize| -> (Option<[f64; 3]>, Option<[f64; 3]>) {
                let p = place
                    .iter()
                    .map(list)
                    .find(|p| f(&p[0]) as usize == i)
                    .expect("carried row placed");
                (Some(arr(&p[1])), p[2].as_array().map(|_| arr(&p[2])))
            };
            s.refresh_carried(at);
            diff_cols(&s, out, &["x", "q", "v", "origin"]).or_else(|| diff_recover_prev(&s, out))
        }
        "after_step" => {
            let moving = rows_of(inp.get("moving").unwrap());
            let was_awake: Vec<bool> = list(inp.get("was_awake").unwrap())
                .iter()
                .map(|v| v.as_bool().unwrap())
                .collect();
            let contacts = contacts_of(inp.get("contacts").unwrap());
            if let Some(g) = inp.get("own_g").and_then(Value::as_array) {
                s.own_g = g.iter().map(arr).collect();
                s.own_g_on = true;
            }
            for (i, on) in list(inp.get("rest_callback").unwrap()).iter().enumerate() {
                s.set_rest_callback(i, on.as_bool().unwrap());
            }
            for (key, rest) in [("rest_listeners", true), ("impact_listeners", false)] {
                for p in list(fx.doc.get(key).unwrap()) {
                    let p = list(p);
                    let (row, id) = (f(&p[0]) as usize, f(&p[1]) as u32);
                    if row < s.len() {
                        if rest {
                            s.on_rest(row, id);
                        } else {
                            s.on_impact(row, id);
                        }
                    }
                }
            }
            s.events_wanted = true;
            let ok = intact(inp);
            s.after_step(
                grid,
                Some(gv),
                &moving,
                contacts.as_ref(),
                &was_awake,
                |i| ok[i],
                &mut writes,
            );
            if let Some(d) = diff_cols(
                &s,
                out,
                &[
                    "grounded",
                    "support",
                    "quiet",
                    "was_tipped",
                    "origin",
                    "spos",
                    "sturn",
                    "g",
                    "known",
                    "grace",
                    "glo",
                    "ghi",
                ],
            )
            .or_else(|| diff_writes(&writes, out))
            {
                return Some(d);
            }
            let mut events = Vec::new();
            s.drain_events(&mut events);
            let want: Vec<Event> = list(out.get("events").unwrap())
                .iter()
                .map(event_of)
                .collect();
            if events.len() != want.len()
                || !events.iter().zip(&want).all(|(a, b)| same_event(a, b))
            {
                return Some(format!("events {events:?}, Python {want:?}"));
            }
            let mut notices = Vec::new();
            s.drain_notices(&mut notices);
            let want: Vec<Notice> = list(out.get("notices").unwrap())
                .iter()
                .map(notice_of)
                .collect();
            if notices != want {
                return Some(format!("notices {notices:?}, Python {want:?}"));
            }
            None
        }
        "render_poses" => {
            s.stepped = rows_of(inp.get("stepped").unwrap());
            s.interpolation_alpha = f(inp.get("alpha").unwrap());
            let (mut rows, mut origins, mut turns) = (Vec::new(), Vec::new(), Vec::new());
            s.render_poses(&mut rows, &mut origins, &mut turns);
            let want = rows_of(out.get("rows").unwrap());
            if rows != want {
                return Some(format!("rows {rows:?}, Python {want:?}"));
            }
            for (k, (o, q)) in list(out.get("origins").unwrap())
                .iter()
                .zip(list(out.get("turns").unwrap()))
                .enumerate()
            {
                if !same_n(&origins[k], &arr::<3>(o)) || !same_n(&turns[k], &arr::<4>(q)) {
                    return Some(format!(
                        "row {}: {:?} {:?}, Python {:?} {:?}",
                        rows[k],
                        origins[k],
                        turns[k],
                        arr::<3>(o),
                        arr::<4>(q)
                    ));
                }
                if s.render_position(rows[k]) != Some(origins[k]) {
                    return Some(format!("render_position({})", rows[k]));
                }
            }
            None
        }
        other => panic!("{other}"),
    }
}

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn soma_after_matches_python() {
    if fixtures().is_empty() {
        eprintln!("skipped: no fixtures (run diff/python/emit_soma_after_fixtures.py)");
        return;
    }
    let fns = [
        "recover",
        "stop_lost",
        "limit_speed",
        "refresh_carried",
        "after_step",
        "render_poses",
    ];
    let (count, report) = run(&fns, check);
    eprintln!("{count} records");
    assert!(count > 0);
    assert!(
        report.is_empty(),
        "{} maps diverge:\n{}",
        report.len(),
        report.join("\n")
    );
}
