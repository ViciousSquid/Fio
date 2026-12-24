//! Where Soma's time goes as the number of moving bodies grows (Rust only;
//! not a comparison with Python). Ignored by default: run with
//! `cargo test --release -p fio-diff --test soma_cost -- --ignored --nocapture`.
//!
//! Each scene drops `n` props (oil drums and task chairs, alternating) onto
//! a lattice over a walled pit, then runs 600 ticks (10 s) with the player
//! standing well away. Printed per scene: the mean and worst tick, and the
//! mean time per tick in each profiler span of Soma's step
//! (`fio_prof::scope!` in `soma::fixed` and `rigid::step`), which is what
//! decides where Soma can use another core.

use fio_diff::{load_world_doc, workspace_root};
use fio_json::Value;
use fio_sim::PlaySession;
use std::collections::BTreeMap;
use std::time::Instant;

/// `tests/diff/maps/soma_pile.json` with its pit widened and `n` props stacked
/// in a lattice over it.
fn pile(n: usize) -> Value {
    let path = workspace_root().join("tests/diff/maps/soma_pile.json");
    let mut doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let things = doc.get("things").and_then(Value::as_array).unwrap().clone();
    let prop = things
        .iter()
        .find(|t| t.get("type").and_then(Value::as_str) == Some("prop_physics"))
        .unwrap()
        .clone();
    let mut start = things
        .iter()
        .find(|t| t.get("type").and_then(Value::as_str) == Some("playerstart"))
        .unwrap()
        .clone();
    start.as_object_mut().unwrap().insert(
        "pos",
        Value::Array(vec![Value::Int(900), Value::Int(40), Value::Int(900)]),
    );
    // The pit: 800 x 800 inside, walls 400 high.
    let walls = [
        ("pit_w", [-408, 200, 0], [16, 400, 832]),
        ("pit_e", [408, 200, 0], [16, 400, 832]),
        ("pit_n", [0, 200, 408], [832, 400, 16]),
        ("pit_s", [0, 200, -408], [832, 400, 16]),
    ];
    for b in doc
        .as_object_mut()
        .unwrap()
        .get_mut("brushes")
        .and_then(Value::as_array_mut)
        .unwrap()
    {
        let name = b
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if let Some((_, pos, size)) = walls.iter().find(|w| w.0 == name) {
            let o = b.as_object_mut().unwrap();
            o.insert(
                "pos",
                Value::Array(pos.iter().map(|&v| Value::Int(v)).collect()),
            );
            o.insert(
                "size",
                Value::Array(size.iter().map(|&v| Value::Int(v)).collect()),
            );
        }
    }
    let mut out = vec![start];
    let per_row = 14;
    for i in 0..n {
        let (x, z, y) = (
            i % per_row,
            (i / per_row) % per_row,
            i / (per_row * per_row),
        );
        let mut t = prop.clone();
        let pos = [
            -364.0 + x as f64 * 56.0,
            60.0 + y as f64 * 70.0,
            -364.0 + z as f64 * 56.0 + (y % 2) as f64 * 20.0,
        ];
        let o = t.as_object_mut().unwrap();
        o.insert(
            "pos",
            Value::Array(pos.iter().map(|&v| Value::Float(v)).collect()),
        );
        let p = o.get_mut("properties").unwrap().as_object_mut().unwrap();
        p.insert("name", Value::Str(format!("P{i}")));
        p.insert(
            "id",
            Value::Str(format!("00000000-0000-5000-8000-{:012}", 100_000 + i)),
        );
        if i % 2 == 1 {
            p.insert(
                "model_path",
                Value::Str("assets/models/1970s/Task_Chair_70s.obj".into()),
            );
            p.insert("collision_shape", Value::Str("simple".into()));
            p.insert(
                "rotation",
                Value::Array(vec![
                    Value::Int(0),
                    Value::Int((i * 37 % 360) as i64),
                    Value::Int(0),
                ]),
            );
        }
        out.push(t);
    }
    doc.as_object_mut()
        .unwrap()
        .insert("things", Value::Array(out));
    doc
}

#[test]
#[ignore]
fn soma_cost_by_body_count() {
    fio_prof::set_enabled(true);
    let env = |k: &str| std::env::var(k).ok();
    // `FIO_PROPS=1000,2000`, `FIO_TICKS=200`: other scenes.
    let props: Vec<usize> = env("FIO_PROPS").map_or(vec![50, 200, 500, 1000], |v| {
        v.split(',').map(|n| n.parse().unwrap()).collect()
    });
    let ticks: usize = env("FIO_TICKS").map_or(600, |v| v.parse().unwrap());
    for n in props {
        let mut world = load_world_doc(&pile(n)).unwrap();
        let t0 = Instant::now();
        let mut session = PlaySession::start(&mut world).expect("Play starts");
        let start_ms = t0.elapsed().as_secs_f64() * 1e3;
        let _ = fio_prof::take();
        let (mut total, mut worst) = (0.0f64, 0.0f64);
        let mut spans: BTreeMap<&'static str, f64> = BTreeMap::new();
        let input = fio_sim::input::TickInput::default();
        for t in 0..ticks {
            let t0 = Instant::now();
            session.step(&mut world, &input);
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            total += ms;
            worst = worst.max(ms);
            if t % 50 == 49 || t == ticks - 1 {
                // Wall time: a stage shared between cores has a span on each.
                let mut all: BTreeMap<&'static str, Vec<(u64, u64)>> = BTreeMap::new();
                for s in fio_prof::take().into_iter().flat_map(|t| t.spans) {
                    all.entry(s.name).or_default().push((s.start_ns, s.end_ns));
                }
                for (name, mut runs) in all {
                    runs.sort_unstable();
                    let (mut wall, mut upto) = (0, 0);
                    for (start, end) in runs {
                        wall += end.max(upto) - start.max(upto);
                        upto = end.max(upto);
                    }
                    *spans.entry(name).or_default() += wall as f64 / 1e6;
                }
            }
        }
        println!(
            "\n{n} props: Play start {start_ms:.1} ms; tick mean {:.3} ms, worst {worst:.2} ms",
            total / ticks as f64
        );
        for (name, ms) in &spans {
            println!(
                "  {name:<24} {:>8.3} ms/tick  {:>5.1}%",
                ms / ticks as f64,
                100.0 * ms / total
            );
        }
        session.stop(&mut world);
    }
}
