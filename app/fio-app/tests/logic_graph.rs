//! The Logic Graph's model: its nodes, pins, wires and words, and what Apply
//! writes, through a session (the window itself: `logic_graph_tests.rs`).

use fio_app::logic_graph::{connections_of, Face, Graph, Metrics};
use fio_json::Value;
use fio_world::{ObjectRef, World};

fn wire(g: &Graph, i: usize) -> String {
    let c = &g.wires[i];
    format!("{}.{} {}.{} {}", g.nodes[c.src].name, c.output, g.nodes[c.dst].name, c.input, c.label())
}

/// No node lies on another.
fn apart(g: &Graph) -> bool {
    let over = |a: &fio_app::logic_graph::Node, b: &fio_app::logic_graph::Node| {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    };
    g.nodes.iter().enumerate().all(|(i, a)| g.nodes[..i].iter().all(|b| !over(a, b)))
}

fn write(w: &mut World, writes: Vec<(ObjectRef, Vec<Value>)>) {
    for (o, io) in writes {
        match o {
            ObjectRef::Thing(h) => drop(w.set_thing_io(h, io)),
            ObjectRef::Brush(h) => drop(w.set_brush_field(h, "io_connections", Value::Array(io))),
        }
    }
}

#[test]
fn a_session_with_the_graph() {
    let doc = fio_json::parse(include_str!("maps/logic_graph.json")).unwrap();
    let mut w = fio_app::mapview::load_doc(&doc).unwrap();
    let metrics = Metrics { pin_r: 7.0, nw: 264.0, nh_hdr: 38.0, nh_pin: 32.0, nh_pad: 10.0 };
    let measure = |_: Face, t: &str| 8.0 * t.chars().count() as f64;
    let mut g = Graph::build(&w, metrics, &measure);
    let node = |g: &Graph, id: &str| g.nodes.iter().position(|n| n.id == id).unwrap();

    // Every named object is a node; one keeps the place the map says.
    let state = node(&g, "t-state");
    assert_eq!((g.nodes[state].x, g.nodes[state].y), (1234.0, -56.5));
    let relay = node(&g, "t-relay");
    assert_eq!((g.nodes[relay].name.as_str(), g.nodes[relay].kind.as_str()), ("relay", "logic_relay"));
    // Only pins in use show, till asked.
    assert_eq!((&g.nodes[relay].rows_in[..], g.nodes[relay].hidden_in()), (&["Trigger".to_string(), "Enable".into()][..], 4));
    g.set_show_all(relay, true);
    assert_eq!(g.nodes[relay].hidden_in(), 0);
    g.set_all_expanded(true);
    assert!(g.nodes.iter().all(|n| n.hidden_in() + n.hidden_out() == 0));
    g.set_all_expanded(false);

    let n = g.wires.len();
    assert_eq!(n, 8);
    let words: Vec<String> = (0..n).map(|i| wire(&g, i)).collect();
    for want in ["relay.OnTrigger door1.Open 1.25s", "pad.OnStartTouch Lamp.TurnOn red  \u{b7}  0.5s  \u{b7}  once", "door1.OnFullyOpen relay.Enable "] {
        assert!(words.iter().any(|w| w == want), "{want} in {words:#?}");
    }
    let by_name = words.iter().position(|w| w.starts_with("door1.OnFullyOpen")).unwrap();
    assert!(g.describe(by_name).contains("a rename will break this wire"));
    // A wire's ends are its pins.
    for c in &g.wires {
        let (a, b) = (g.nodes[c.src].pin(&g.metrics, true, &c.output), g.nodes[c.dst].pin(&g.metrics, false, &c.input));
        assert_eq!((a.0, b.0), (g.nodes[c.src].x + g.nodes[c.src].w, g.nodes[c.dst].x));
    }
    // What no wire can show is told, and kept.
    let undrawable = [
        "<unnamed>.OnTrigger \u{2192} relay.Trigger",
        "horn.OnNothing \u{2192} twin.TurnOn",
        "pad.OnTrigger \u{2192} door1.Explode",
        "pad.OnTrigger \u{2192} gone.Open",
        "panel.OnFloor9 \u{2192} relay.Trigger",
    ];
    assert_eq!(g.undrawable_report(&w), undrawable);

    // A wire drawn, and drawn again: one.
    let (pad, twin) = (node(&g, "b-pad"), node(&g, "t-lamp3"));
    for _ in 0..2 {
        g.connect(pad, "OnTrigger", twin, "TurnOff", "", 0.0, false);
        assert_eq!(g.wires.len(), n + 1);
    }
    let (door, horn) = (node(&g, "b-door"), node(&g, "t-horn"));
    g.connect(door, "OnFullyClosed", horn, "PlaySound", "", 0.0, false);
    assert!(g.edit_wire(n + 1, "loud", 2.5, true));
    assert_eq!(wire(&g, n + 1), "door1.OnFullyClosed horn.PlaySound loud  \u{b7}  2.5s  \u{b7}  once");
    g.arrange();
    assert!(apart(&g));
    let timer = node(&g, "t-timer");
    g.remove_wires(g.wires_of(timer));
    assert_eq!(g.wires.len(), n);
    let found: Vec<&str> = g.find(" LAMP").into_iter().map(|i| g.nodes[i].name.as_str()).collect();
    assert_eq!(found, ["Lamp"]);
    assert_eq!(g.find("light").len(), 3);

    let done = g.apply(&w);
    assert_eq!((done.count, done.skipped, done.gone), (n, 0, false));
    write(&mut w, done.writes);
    let of = |id: &str| connections_of(&w, w.lookup_id(id).unwrap()).to_vec();
    assert!(of("t-timer").is_empty());
    // By UUID: two are called `twin`.
    let text = |c: &Value, k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    assert!(of("b-pad").iter().any(|c| text(c, "target_id") == "t-lamp3" && text(c, "input") == "TurnOff"));
    // The ones it could not show are still there.
    assert!(of("b-pad").iter().any(|c| text(c, "target") == "gone") && of("t-horn").len() == 1);
    assert_eq!(g.apply(&w).writes, [], "nothing left to write");
}
