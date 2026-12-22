//! The Logic Graph's window, run on a window-less app with a pointer and
//! keys: wiring by dragging, Apply as one undo step, what an undo, a delete
//! and another map do to it, and where the nodes' places go.

use crate::{headless_app, App};
use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, Rect};
use fio_editor::{Command, Editor};
use fio_json::Value;

const MAP: &str = r#"{
  "brushes": [
    {"id": "b-pad", "name": "pad", "pos": [0, 0, 0], "size": [64, 64, 64], "is_trigger": true,
     "io_connections": [{"output": "OnTrigger", "target": "nobody", "input": "Open", "parameter": "", "delay": 0.0, "fire_once": false}]},
    {"id": "b-door", "name": "door1", "pos": [200, 0, 0], "size": [64, 128, 16], "is_door": true}
  ],
  "things": [
    {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "t-lamp"}}
  ]
}"#;

pub(crate) struct Desk {
    pub app: App,
    pub ctx: egui::Context,
    at: Pos2,
    time: f64,
}

impl Desk {
    pub fn new(tag: &str, map: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("fio-logic-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = fio_sim::assets::default_project_root();
        let ed = Editor::load_doc(
            &fio_json::parse(map).unwrap(),
            fio_editor::default_registry(Some(&root)),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap();
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let mut app = headless_app(ed, dir);
        app.egui_ctx = ctx.clone();
        Desk { app, ctx, at: pos2(-10.0, -10.0), time: 0.0 }
    }

    pub fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.02;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| {
            app.logic_graph_keys(ui.ctx());
            app.logic_graph_window(ui.ctx());
            app.logic_wizard_window(ui.ctx());
            app.cutscene_window(ui.ctx());
        });
        out.textures_delta.clear();
        self.app.sim_home();
    }

    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![Event::PointerMoved(self.at)]);
        }
    }

    fn button(&self, pressed: bool) -> Event {
        Event::PointerButton { pos: self.at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    pub fn drag(&mut self, from: Pos2, to: Pos2) {
        self.at = from;
        self.settle();
        self.frame(vec![self.button(true)]);
        for k in 1..=4 {
            self.at = from + (to - from) * (k as f32 / 4.0);
            self.frame(vec![Event::PointerMoved(self.at)]);
        }
        self.frame(vec![self.button(false)]);
        self.settle();
    }

    pub fn click(&mut self, at: Pos2) {
        self.drag(at, at);
        // Not the first half of a double click.
        self.time += 1.0;
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.frame(vec![Event::ModifiersChanged(modifiers), event(true), event(false)]);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        self.settle();
    }

    pub fn io(&self, id: &str) -> Vec<Value> {
        self.app.connection_records(self.app.ed.world.lookup_id(id).unwrap())
    }

    fn graph(&self) -> &fio_app::logic_graph::Graph {
        self.app.ui.logic_graph.graph.as_ref().unwrap()
    }

    fn node(&self, name: &str) -> usize {
        self.graph().nodes.iter().position(|n| n.name == name).unwrap()
    }

    fn pin(&self, node: &str, output: bool, pin: &str) -> Pos2 {
        let g = self.graph();
        let w = &self.app.ui.logic_graph;
        w.to_screen(w.view, g.nodes[self.node(node)].pin(&g.metrics, output, pin))
    }

    fn header(&self, node: &str) -> Pos2 {
        let n = &self.graph().nodes[self.node(node)];
        let w = &self.app.ui.logic_graph;
        w.to_screen(w.view, (n.x + 40.0, n.y + 12.0))
    }

    fn open_graph(&mut self) {
        self.app.open_logic_graph();
        self.settle();
    }

    /// Drag the pad's OnTrigger onto the lamp's TurnOn.
    fn wire(&mut self) {
        let pad = self.node("pad");
        self.app.ui.logic_graph.graph.as_mut().unwrap().set_show_all(pad, true);
        let from = self.pin("pad", true, "OnTrigger");
        // The lamp's pins open once the wire is under way.
        self.at = from;
        self.settle();
        self.frame(vec![self.button(true)]);
        self.at = from + vec2(20.0, 0.0);
        self.frame(vec![Event::PointerMoved(self.at)]);
        self.at = self.pin("lamp", false, "TurnOn");
        self.frame(vec![Event::PointerMoved(self.at)]);
        self.frame(vec![self.button(false)]);
        self.settle();
    }
}

#[test]
fn a_wire_dragged_and_applied_is_one_undo_step_and_aims_by_uuid() {
    let mut d = Desk::new("wire", MAP);
    let before = fio_json::dumps_compact(&d.app.ed.level_data());
    d.open_graph();
    assert!(d.app.ui.logic_graph.status.starts_with("\u{26a0} 1 connection cannot be shown"), "{}", d.app.ui.logic_graph.status);
    d.wire();
    assert!(d.app.ui.logic_graph.dirty);
    assert_eq!(d.app.ui.logic_graph.status, "Unsaved changes \u{2014} press Apply to save.");
    assert_eq!(d.io("b-pad").len(), 1, "nothing written before Apply");
    d.key(Key::S, Modifiers::COMMAND);
    assert_eq!(d.app.ui.logic_graph.status, "Applied \u{2014} 1 connection(s) written to entities.");
    let want = r#"{"output":"OnTrigger","target":"lamp","input":"TurnOn","parameter":"","delay":0.0,"fire_once":false,"target_id":"t-lamp"}"#;
    let io = d.io("b-pad");
    assert_eq!(fio_json::dumps_compact(&io[0]), want);
    assert_eq!(io.len(), 2, "the one that cannot be shown stays");
    // One step back, and the graph follows.
    d.app.edit_now(Command::Undo);
    d.settle();
    assert_eq!(d.io("b-pad").len(), 1);
    assert_eq!(d.graph().wires.len(), 0);
    d.app.ed.world.set_level_value("logic_graph", None);
    assert_eq!(fio_json::dumps_compact(&d.app.ed.level_data()), before);
    // Applying what the map already holds is no step.
    let serial = d.app.ed.revision;
    d.app.apply_logic_graph();
    assert_eq!(d.app.ed.revision, serial);
}

#[test]
fn edits_outlive_an_undo_and_a_deleted_target_is_skipped() {
    let mut d = Desk::new("keep", MAP);
    d.open_graph();
    d.wire();
    let door = d.app.ed.world.lookup_id("b-door").unwrap();
    d.app.edit_now(Command::RemoveObjects { label: "Delete".into(), objects: vec![door] });
    d.settle();
    assert!(d.app.ui.logic_graph.dirty);
    assert_eq!(
        d.app.ui.logic_graph.status,
        "The map changed; unsaved graph edits kept \u{2014} press Apply to save. 1 entity is no longer in the map and will be skipped."
    );
    d.app.apply_logic_graph();
    assert_eq!(
        d.app.ui.logic_graph.status,
        "Applied \u{2014} 1 connection(s) written to entities. 1 entity no longer in the map skipped."
    );
    assert_eq!(d.io("b-pad").len(), 2);
}

#[test]
fn a_moved_node_goes_to_the_map_without_an_edit() {
    let mut d = Desk::new("move", MAP);
    d.open_graph();
    let at = d.header("lamp");
    let was = d.graph().nodes[d.node("lamp")].x;
    d.drag(at, at + vec2(60.0, 40.0));
    let n = &d.graph().nodes[d.node("lamp")];
    assert!(n.x > was + 10.0);
    let places = fio_app::logic_graph::saved_positions(&d.app.ed.world);
    assert_eq!(places.get("t-lamp"), Some(&(n.x, n.y)));
    assert!(!d.app.ed.is_modified() && !d.app.ui.logic_graph.dirty);
    // Another map: another graph.
    d.app.logic_graph_map_changed();
    d.settle();
    assert_eq!(d.graph().nodes.len(), 3);
}

#[test]
fn a_chosen_wire_is_deleted_by_the_key() {
    let mut d = Desk::new("delete", MAP);
    d.open_graph();
    d.wire();
    // F frames it; its middle is on the wire.
    let (a, b) = (d.pin("pad", true, "OnTrigger"), d.pin("lamp", false, "TurnOn"));
    assert_eq!(d.graph().wires.len(), 1);
    d.click(a + (b - a) * 0.5);
    d.key(Key::Delete, Modifiers::NONE);
    assert_eq!(d.graph().wires.len(), 0);
}
