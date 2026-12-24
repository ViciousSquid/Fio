//! The Logic Wizard against Python's (`tests/diff/fixtures/logic_wizard`, written
//! by `diff/python/emit_logic_wizard_fixtures.py`): the same scenarios, and
//! for each the same entities, connections and last message in the map; and
//! what Cancel, undo and an open graph do.

use crate::logic_graph_tests::Desk;
use fio_app::logic_wizard::SCENARIOS;
use fio_editor::Command;
use fio_json::{Map, Value};

const EMPTY: &str = r#"{"brushes": [], "things": []}"#;

fn fixture() -> Vec<Value> {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/logic_wizard/scenarios.json");
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap().as_array().unwrap().clone()
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap()
}

/// The saved record of a named object, without its connections.
fn saved(d: &Desk, name: &str) -> (Map, Vec<Value>) {
    let level = d.app.ed.level_data();
    let of = |k: &str| level.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let named = |r: &Value| {
        let holder = r.get("properties").unwrap_or(r);
        holder.get("name").and_then(Value::as_str) == Some(name)
    };
    let all: Vec<Value> = of("brushes").into_iter().chain(of("things")).filter(named).collect();
    assert_eq!(all.len(), 1, "one '{name}'");
    let mut rec = all[0].as_object().unwrap().clone();
    let io = rec.remove("io_connections").and_then(|v| v.as_array().cloned()).unwrap_or_default();
    (rec, io)
}

fn by_key(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut m = m.clone();
            m.sort_keys();
            let inner: Vec<String> = m.iter().map(|(k, v)| format!("{:?}: {}", k.as_str(), by_key(v))).collect();
            format!("{{{}}}", inner.join(", "))
        }
        other => fio_json::dumps_compact(other),
    }
}

/// Go through the wizard, making an entity for every role.
fn run(d: &mut Desk, row: usize, delay: f64) {
    d.app.open_logic_wizard();
    d.settle();
    d.app.ui.logic_wizard.choose(row);
    d.app.wizard_next();
    d.settle();
    for role in 0..SCENARIOS[row].roles.len() {
        d.app.wizard_create(role);
    }
    d.settle();
    d.app.wizard_next();
    d.app.ui.logic_wizard.delay = delay;
    d.settle();
    d.app.wizard_next();
    d.settle();
    d.app.wizard_next();
}

#[test]
fn every_scenario_leaves_in_the_map_what_pythons_does() {
    let cases = fixture();
    assert_eq!(cases.len(), SCENARIOS.len());
    for (row, case) in cases.iter().enumerate() {
        let (sc, want) = (&SCENARIOS[row], case.get("scenario").unwrap());
        for (k, v) in [("id", sc.id), ("title", sc.title), ("icon", sc.icon), ("short", sc.short), ("desc", sc.desc)] {
            // Rust says "world" (PARITY.md).
            let said = text(want, k).replace("Level Exit", "World Exit").replace("changes level", "changes world").replace("level changer", "world changer");
            assert_eq!(v, said, "{}", sc.id);
        }
        let wiring: Vec<Value> = sc
            .wiring
            .iter()
            .map(|w| Value::Array([w.source, w.output, w.target, w.input].map(|s| Value::Str(s.into())).to_vec()))
            .collect();
        assert_eq!(&Value::Array(wiring), want.get("wiring").unwrap(), "{}", sc.id);
        let roles: Vec<Value> =
            sc.roles.iter().map(|r| Value::Array([r.id, r.kind, &r.desc.replace("world changer", "level changer")].map(|s| Value::Str(s.into())).to_vec())).collect();
        assert_eq!(&Value::Array(roles), want.get("roles").unwrap(), "{}", sc.id);
        let own = want.get("params").unwrap().as_array().unwrap().first();
        assert_eq!(own.is_some(), sc.once.is_some());
        if let (Some(p), Some(o)) = (own, sc.once) {
            assert_eq!((text(p, "label"), text(p, "help"), p.get("default").unwrap()), (o.label, o.help, &Value::Bool(o.default)));
        }

        let mut d = Desk::new(&format!("wizard-{}", sc.id), EMPTY);
        let before = fio_json::dumps_compact(&d.app.ed.level_data());
        run(&mut d, row, 1.5);
        let said = case.get("said").unwrap().as_array().unwrap()[0].as_array().unwrap();
        let got = d.app.ui.logic_wizard.said.clone().unwrap();
        assert_eq!((Some(got.0), Some(got.1.as_str())), (said[0].as_str(), said[1].as_str()), "{}", sc.id);
        // The ids are this run's own: told by the names, which are Python's.
        let mut text = case.clone();
        let mut names = Vec::new();
        for (role, rec) in case.get("made").unwrap().as_object().unwrap().iter() {
            let holder = rec.get("properties").unwrap_or(rec);
            let (own, _) = saved(&d, holder.get("name").and_then(Value::as_str).unwrap());
            let own = own.get("id").or_else(|| own.get("properties").and_then(|p| p.get("id"))).unwrap().as_str().unwrap().to_string();
            let was = holder.get("id").and_then(Value::as_str).unwrap();
            text = fio_json::parse(&fio_json::dumps_compact(&text).replace(was, &own)).unwrap();
            names.push((role.as_str().to_string(), holder.get("name").and_then(Value::as_str).unwrap().to_string()));
        }
        let wires = text.get("wires").unwrap().as_array().unwrap();
        for (role, name) in &names {
            let (mut rec, io) = saved(&d, name);
            if rec.get("type").and_then(Value::as_str) == Some("playerstart") {
                // Python numbers a new start, and makes the only one the
                // primary, at the next load; here it is done at once.
                let Some(Value::Object(p)) = rec.get_mut("properties") else { panic!() };
                assert_eq!(p.remove("creation_index"), Some(Value::Int(0)));
                assert_eq!(p.insert("primary", Value::Bool(false)), Some(Value::Bool(true)));
            }
            assert_eq!(by_key(&Value::Object(rec)), by_key(text.get("made").unwrap().get(role).unwrap()), "{}: {role}", sc.id);
            let want: Vec<String> = wires
                .iter()
                .map(|w| w.as_array().unwrap())
                .filter(|w| w[0].as_str() == Some(role))
                .map(|w| fio_json::dumps_compact(&w[1]))
                .collect();
            assert_eq!(io.iter().map(fio_json::dumps_compact).collect::<Vec<_>>(), want, "{}: {role}", sc.id);
        }
        // All of it is one step, and the graph opens on it.
        d.settle();
        assert_eq!(d.app.ui.logic_graph.graph.as_ref().unwrap().wires.len(), sc.wiring.len(), "{}", sc.id);
        d.app.edit_now(Command::Undo);
        assert_eq!(fio_json::dumps_compact(&d.app.ed.level_data()), before, "{}", sc.id);
    }
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let mut d = Desk::new("wizard-cancel", EMPTY);
    let before = fio_json::dumps_compact(&d.app.ed.level_data());
    d.app.open_logic_wizard();
    d.app.wizard_next();
    d.app.wizard_create(0);
    d.settle();
    d.app.wizard_next();
    assert_eq!(d.app.ui.logic_wizard.page, 1, "the monster is not chosen yet");
    d.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!d.app.ui.logic_wizard.open);
    assert_eq!(fio_json::dumps_compact(&d.app.ed.level_data()), before);
}

/// With the graph open the wires go there, and Apply writes them.
#[test]
fn an_open_graph_takes_the_wires_for_review() {
    let mut d = Desk::new("wizard-graph", EMPTY);
    d.app.open_logic_graph();
    d.settle();
    let row = SCENARIOS.iter().position(|s| s.id == "relay_chain").unwrap();
    run(&mut d, row, 0.0);
    let (title, said) = d.app.ui.logic_wizard.said.take().unwrap();
    assert_eq!(title, "Wizard complete");
    assert!(said.starts_with("2 connection(s) added.\n\nPress"), "{said}");
    d.settle();
    assert!(d.app.ui.logic_graph.dirty);
    assert_eq!(d.app.ui.logic_graph.status, "Unsaved changes \u{2014} press Apply to save.");
    assert_eq!(saved(&d, "LogicRelay_1").1.len(), 0);
    d.app.apply_logic_graph();
    let (_, io) = saved(&d, "LogicRelay_1");
    let (next, _) = saved(&d, "LogicRelay_2");
    assert_eq!(io.len(), 1);
    assert_eq!(io[0].get("target_id"), next.get("properties").and_then(|p| p.get("id")));
}
