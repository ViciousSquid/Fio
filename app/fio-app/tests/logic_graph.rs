//! The Logic Graph's model against Python's `LogicGraphScene`
//! (`tests/diff/fixtures/logic_graph/session.json`, written by
//! `diff/python/emit_logic_graph_fixtures.py`): the same nodes, places, pins,
//! wires, words and saved connections after every step of a session.

use fio_app::logic_graph::{connections_of, Face, Graph, Metrics};
use fio_json::Value;
use fio_logic::connection::OutputConnection;
use fio_world::{ObjectRef, World};

fn fixture() -> Value {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/logic_graph/session.json");
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or_else(|| panic!("{k}"))
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k}"))
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).unwrap_or_else(|| panic!("{k}"))
}

fn names(v: &Value, k: &str) -> Vec<String> {
    list(v, k).iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

/// Inputs of a GUI that Python has not (Rust only): left out of what is
/// compared.
const RUST_ONLY: [&str; 3] = ["SetGuiCharacter", "ChooseCharacter", "HighlightElement"];

fn check(step: &str, g: &Graph, w: &World, want: &Value) {
    let nodes = list(want, "nodes");
    assert_eq!(g.nodes.len(), nodes.len(), "{step}");
    for (n, p) in g.nodes.iter().zip(nodes) {
        let at = format!("{step}: {}", n.name);
        assert_eq!((n.id.as_str(), n.name.as_str(), n.kind.as_str()), (text(p, "id"), text(p, "name"), text(p, "kind")));
        assert_eq!(n.outputs, names(p, "outputs"), "{at}");
        assert_eq!(n.inputs, names(p, "inputs"), "{at}");
        assert_eq!(n.rows_out, names(p, "rows_out"), "{at}");
        assert_eq!(n.rows_in, names(p, "rows_in"), "{at}");
        assert_eq!((n.x, n.y, n.w, n.h), (num(p, "x"), num(p, "y"), num(p, "w"), num(p, "h")), "{at}");
        let hidden: Vec<i64> = list(p, "hidden").iter().filter_map(Value::as_i64).collect();
        assert_eq!([n.hidden_in() as i64, n.hidden_out() as i64], hidden[..], "{at}");
    }
    let wires = list(want, "wires");
    assert_eq!(g.wires.len(), wires.len(), "{step}");
    for (i, (c, p)) in g.wires.iter().zip(wires).enumerate() {
        assert_eq!(vec![g.nodes[c.src].name.clone(), c.output.clone()], names(p, "from"), "{step}");
        assert_eq!(vec![g.nodes[c.dst].name.clone(), c.input.clone()], names(p, "to"), "{step}");
        assert_eq!(c.label(), text(p, "label"), "{step}");
        assert_eq!(g.describe(i), text(p, "tip"), "{step}");
        let ends: Vec<(f64, f64)> =
            list(p, "ends").iter().map(|e| e.as_array().unwrap()).map(|e| (e[0].as_f64().unwrap(), e[1].as_f64().unwrap())).collect();
        let m = &g.metrics;
        assert_eq!(vec![g.nodes[c.src].pin(m, true, &c.output), g.nodes[c.dst].pin(m, false, &c.input)], ends, "{step}: wire {i}");
    }
    assert_eq!(g.undrawable_report(w), names(want, "undrawable"), "{step}");
}

#[test]
fn a_session_with_the_graph_is_pythons() {
    let f = fixture();
    let mut w = fio_diff::load_world_doc(f.get("level").unwrap()).unwrap();
    let m = f.get("metrics").unwrap();
    let metrics = Metrics { pin_r: num(m, "pin_r"), nw: num(m, "nw"), nh_hdr: num(m, "nh_hdr"), nh_pin: num(m, "nh_pin"), nh_pad: num(m, "nh_pad") };
    let widths = f.get("widths").unwrap();
    let measure = |face: Face, t: &str| if RUST_ONLY.contains(&t) { 0.0 } else { num(widths.get(&format!("{face:?}")).unwrap(), t) };
    let mut g = Graph::build(&w, metrics, &measure);
    for n in &mut g.nodes {
        n.inputs.retain(|i| !RUST_ONLY.contains(&i.as_str()));
    }
    for (i, s) in list(&f, "steps").iter().enumerate() {
        let what = text(s, "do");
        let node = |g: &Graph, k: &str| g.nodes.iter().position(|n| n.id == text(s, k)).unwrap();
        let on = || s.get("on").is_some_and(Value::truthy);
        match what {
            "build" => {}
            "expand" => {
                let n = node(&g, "node");
                g.set_show_all(n, true);
            }
            "all" => g.set_all_expanded(on()),
            "reveal" => {
                let n = node(&g, "node");
                g.reveal_targets(n, on());
            }
            "connect" => {
                let (a, b) = (node(&g, "src"), node(&g, "dst"));
                g.connect(a, text(s, "output"), b, text(s, "input"), "", 0.0, false);
            }
            "edit" => {
                assert!(g.edit_wire(num(s, "wire") as usize, text(s, "parameter"), num(s, "delay"), true));
            }
            "arrange" => g.arrange(),
            "clear" => {
                let n = node(&g, "node");
                g.remove_wires(g.wires_of(n));
            }
            "find" => {
                let found: Vec<String> = g.find(text(s, "text")).into_iter().map(|i| g.nodes[i].name.clone()).collect();
                assert_eq!(found, names(s, "found"));
                continue;
            }
            "apply" => {
                let done = g.apply(&w);
                assert_eq!((done.count as f64, done.skipped, done.gone), (num(s, "count"), 0, false));
                for (o, io) in done.writes {
                    match o {
                        ObjectRef::Thing(h) => drop(w.set_thing_io(h, io)),
                        ObjectRef::Brush(h) => drop(w.set_brush_field(h, "io_connections", Value::Array(io))),
                    }
                }
                for (id, want) in s.get("saved").unwrap().as_object().unwrap().iter() {
                    let have: Vec<Value> = connections_of(&w, w.lookup_id(id.as_str()).unwrap())
                        .iter()
                        .map(|c| Value::Object(OutputConnection::from_value(c).unwrap().to_dict()))
                        .collect();
                    assert_eq!(fio_json::dumps_compact(&Value::Array(have)), fio_json::dumps_compact(want), "{}", id.as_str());
                }
                assert_eq!(fio_json::dumps_compact(&g.level_value().unwrap()), fio_json::dumps_compact(s.get("positions").unwrap()));
                // Nothing left to write.
                assert_eq!(g.apply(&w).writes, []);
                continue;
            }
            other => panic!("step '{other}'"),
        }
        check(&format!("step {i} ({what})"), &g, &w, s.get("view").unwrap());
    }
}
