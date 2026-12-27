//! The Logic Wizard: every scenario makes its entities and wires them, all of
//! it one step; and what Cancel and an open graph do.

use crate::logic_graph_tests::Desk;
use fio_app::logic_wizard::SCENARIOS;
use fio_editor::Command;
use fio_json::{Map, Value};

const EMPTY: &str = r#"{"brushes": [], "things": []}"#;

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
fn every_scenario_makes_and_wires_what_it_says() {
    for (row, sc) in SCENARIOS.iter().enumerate() {
        let mut d = Desk::new(&format!("wizard-{}", sc.id), EMPTY);
        let before = fio_json::dumps_compact(&d.app.ed.level_data());
        run(&mut d, row, 1.5);
        let (title, said) = d.app.ui.logic_wizard.said.clone().unwrap();
        assert_eq!(title, "Wizard complete", "{}", sc.id);
        assert!(said.starts_with(&format!("{} connection(s) saved", sc.wiring.len())), "{}: {said}", sc.id);
        let level = d.app.ed.level_data();
        let of = |k: &str| level.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        let made: Vec<Value> = of("brushes").into_iter().chain(of("things")).collect();
        assert_eq!(made.len(), sc.roles.len(), "{}", sc.id);
        let property = |o: &Value, k: &str| o.get("properties").unwrap_or(o).get(k).and_then(Value::as_str).unwrap_or("").to_string();
        // Every wire goes from one that was made to another, late as asked,
        // by UUID, and what it says is understood.
        let mut wires = Vec::new();
        for o in &made {
            for c in o.get("io_connections").and_then(Value::as_array).into_iter().flatten() {
                let to = made.iter().find(|t| Some(property(t, "id").as_str()) == c.get("target_id").and_then(Value::as_str));
                let to = to.unwrap_or_else(|| panic!("{}: {c:?} goes nowhere", sc.id));
                assert_eq!(c.get("target").and_then(Value::as_str), Some(property(to, "name").as_str()));
                assert_eq!(c.get("delay").and_then(Value::as_f64), Some(1.5));
                let word = |k: &str| c.get(k).and_then(Value::as_str).unwrap().to_string();
                wires.push((word("output"), word("input")));
            }
        }
        let mut want: Vec<_> = sc.wiring.iter().map(|w| (w.output.to_string(), w.input.to_string())).collect();
        wires.sort();
        want.sort();
        assert_eq!(wires, want, "{}", sc.id);
        assert!(fio_app::map_reports::validate(&d.app.ed.world).problems.is_empty(), "{}", sc.id);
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
