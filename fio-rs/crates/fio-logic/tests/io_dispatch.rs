//! Ports of tests/logic/test_io_dispatch.py (the dispatch part; the
//! LogicCamera cutscene tests belong to the simulation) and
//! tests/io/test_io_zero_delay_loops.py.

mod common;

use common::*;
use fio_json::Value;
use fio_logic::{EntityRef, IoManager, OutputConnection, MAX_CHAIN_DEPTH};

fn t() -> Value {
    Value::Bool(true)
}

struct Net {
    io: IoManager,
    host: MockHost,
    log: Log,
}

impl Net {
    fn new() -> Self {
        Net {
            io: IoManager::new(),
            host: MockHost::new(),
            log: new_log(),
        }
    }
    fn add(&mut self, name: &str, flag: Option<&str>) -> EntityRef {
        match flag {
            Some(f) => self.host.brush(name, &[(f, t())]),
            None => self.host.brush(name, &[]),
        }
    }
    fn by(&self, name: &str) -> EntityRef {
        use fio_logic::IoHost;
        self.host.find_by_name(name).unwrap()
    }
    fn connect(
        &mut self,
        source: &str,
        output: &str,
        target: &str,
        f: impl FnOnce(OutputConnection) -> OutputConnection,
    ) -> usize {
        let src = self.by(source);
        use fio_logic::IoHost;
        let tid = self
            .host
            .find_by_name(target)
            .map(|e| self.host.id(e))
            .unwrap_or_default();
        let c = f(OutputConnection::new(output, target, "Fire").with_target_id(&tid));
        self.host.add_conn(src, c)
    }
    fn fire(&mut self, source: &str, output: &str, value: Option<&str>) {
        let e = self.by(source);
        self.io.fire_output(&mut self.host, e, output, value, None);
    }
    fn names(&self) -> Vec<String> {
        names(&self.log)
    }
    fn log_entries(&self) -> Vec<(String, String, String)> {
        self.log.lock().unwrap().clone()
    }
}

fn id_conn(c: OutputConnection) -> OutputConnection {
    c
}

// --- A single hop --------------------------------------------------------------

#[test]
fn firing_an_output_runs_the_targets_input() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", id_conn);
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    assert_eq!(
        n.log_entries(),
        vec![("door".into(), "Fire".into(), "".into())]
    );
}

#[test]
fn no_connections_and_output_matching() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    recording_handler(&mut n.io, &n.log, "brush", "Fire");
    n.fire("button", "OnTrigger", None);
    assert!(n.names().is_empty());
    // test_only_connections_matching_the_output_name_fire
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("a", Some("is_door"));
    n.add("b", Some("is_door"));
    n.connect("button", "OnStartTouch", "a", id_conn);
    n.connect("button", "OnEndTouch", "b", id_conn);
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnStartTouch", None);
    assert_eq!(n.names(), ["a"]);
    // test_output_matching_ignores_case
    n.fire("button", "onendtouch", None);
    assert_eq!(n.names(), ["a", "b"]);
}

// --- Target resolution -------------------------------------------------------------

#[test]
fn the_stable_id_is_preferred_over_the_name() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    // An impostor with the same name, earlier in the scene.
    let impostor = n.host.brush("door", &[("is_door", t())]);
    n.host.set_prop(impostor, "id", s("some-other-id"));
    let real = n.host.brush("door", &[("is_door", t())]);
    let real_id = n.host.id(real);
    let src = n.by("button");
    n.host.add_conn(
        src,
        OutputConnection::new("OnTrigger", "door", "Fire").with_target_id(&real_id),
    );
    let hit: std::sync::Arc<std::sync::Mutex<Vec<EntityRef>>> = Default::default();
    let h2 = hit.clone();
    n.io.register_custom("door", "Fire", move |_io, _h, e, _p| {
        h2.lock().unwrap().push(e);
        Ok(())
    });
    n.fire("button", "OnTrigger", None);
    assert_eq!(*hit.lock().unwrap(), vec![real]);
}

#[test]
fn name_fallback_and_missing_targets() {
    // test_a_connection_with_no_id_falls_back_to_the_name
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", |c| c.with_target_id(""));
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    assert_eq!(n.names(), ["door"]);
    // test_a_missing_target_is_skipped_without_taking_the_tick_down
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "ghost", id_conn);
    n.connect("button", "OnTrigger", "door", id_conn);
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    assert_eq!(n.names(), ["door"]);
    assert!(n
        .host
        .errors()
        .iter()
        .any(|m| m == "I/O: Target 'ghost' (id=) not found!"));
}

#[test]
fn deleted_targets_are_skipped() {
    // test_a_target_deleted_before_dispatch_is_skipped
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    let door = n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", id_conn);
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.host.remove(door);
    n.fire("button", "OnTrigger", None);
    assert!(n.names().is_empty());
    // test_a_target_deleted_during_dispatch_is_skipped
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    for name in ["first", "doomed", "last"] {
        n.add(name, Some("is_door"));
        n.connect("button", "OnTrigger", name, id_conn);
    }
    let doomed = n.by("doomed");
    let log = n.log.clone();
    n.io.register_custom("door", "Fire", move |_io, host, e, p| {
        let name = host
            .props(e)
            .unwrap()
            .get("name")
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        log.lock()
            .unwrap()
            .push((name.clone(), "Fire".into(), p.into()));
        if name == "first" {
            // Delete it (the mock's finders skip entities marked removed).
            host.props_mut(doomed)
                .unwrap()
                .insert("__removed", Value::Bool(true));
        }
        Ok(())
    });
    n.fire("button", "OnTrigger", None);
    assert_eq!(n.names(), ["first", "last"]);
}

#[test]
fn a_target_replaced_between_firings_receives_the_input() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    let original = n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", id_conn);
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    let id = n.host.id(original);
    n.host.remove(original);
    let replacement = n.host.brush("door", &[("is_door", t())]);
    n.host.set_prop(replacement, "id", s(&id));
    n.fire("button", "OnTrigger", None);
    assert_eq!(n.names(), ["door"]);
    use fio_logic::IoHost;
    assert_eq!(n.host.find_by_id(&id), Some(replacement));
}

// --- Parameters ----------------------------------------------------------------------

#[test]
fn parameters_and_pass_through() {
    let run = |param: &str, value: Option<&str>| -> Vec<(String, String, String)> {
        let mut n = Net::new();
        n.add("button", Some("is_trigger"));
        n.add("door", Some("is_door"));
        n.connect("button", "OnTrigger", "door", |c| c.with_parameter(param));
        recording_handler(&mut n.io, &n.log, "door", "Fire");
        n.fire("button", "OnTrigger", value);
        n.log_entries()
    };
    let one = |p: &str| vec![("door".to_string(), "Fire".to_string(), p.to_string())];
    // test_the_authored_parameter_reaches_the_handler
    assert_eq!(run("slow", None), one("slow"));
    // test_a_blank_parameter_inherits_the_fired_value
    assert_eq!(run("", Some("dynamic")), one("dynamic"));
    // test_an_authored_parameter_wins_over_the_fired_value
    assert_eq!(run("authored", Some("dynamic")), one("authored"));
    // VALUE_TOKEN substitution
    assert_eq!(run("chosen={value}", Some("row 3")), one("chosen=row 3"));
    assert_eq!(run("chosen={value}", None), one("chosen="));
}

// --- Delays --------------------------------------------------------------------------

#[test]
fn delays() {
    // test_a_delayed_connection_does_not_fire_immediately / ..._fires_once_its_time_arrives
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", |c| c.with_delay(2.0));
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    assert!(n.names().is_empty());
    n.io.update(&mut n.host, 1.0);
    assert!(n.names().is_empty());
    n.io.update(&mut n.host, 1.0);
    assert_eq!(
        n.log_entries(),
        vec![("door".into(), "Fire".into(), "".into())]
    );
    // test_a_delayed_connection_fires_exactly_once
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", |c| c.with_delay(0.5));
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    for _ in 0..20 {
        n.io.update(&mut n.host, 0.1);
    }
    assert_eq!(n.names().len(), 1);
}

#[test]
fn delays_deliver_in_time_order_not_wiring_order() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    for (name, d) in [("late", 0.9), ("early", 0.1), ("middle", 0.5)] {
        n.add(name, Some("is_door"));
        n.connect("button", "OnTrigger", name, |c| c.with_delay(d));
    }
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    for _ in 0..10 {
        n.io.update(&mut n.host, 0.1);
    }
    assert_eq!(n.names(), ["early", "middle", "late"]);
}

#[test]
fn events_due_in_one_update_fire_in_queue_order() {
    // test_several_delays_landing_in_one_tick_all_fire -- and the order is
    // the queue's, not the due time's (Python iterates pending_events).
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    for (name, d) in [("c", 0.3), ("a", 0.1), ("b", 0.2)] {
        n.add(name, Some("is_door"));
        n.connect("button", "OnTrigger", name, |c| c.with_delay(d));
    }
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    n.io.update(&mut n.host, 1.0);
    assert_eq!(n.names(), ["c", "a", "b"]);
}

#[test]
fn pending_events_and_reset() {
    // test_a_target_deleted_while_an_event_is_pending_is_skipped
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    let door = n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", |c| c.with_delay(1.0));
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    n.host.remove(door);
    n.io.update(&mut n.host, 2.0);
    assert!(n.names().is_empty());
    // test_resetting_the_manager_drops_pending_events
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", |c| c.with_delay(1.0));
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    n.io.reset();
    n.io.update(&mut n.host, 5.0);
    assert!(n.names().is_empty());
    assert!(n.io.pending_events().is_empty());
}

// --- fire_once ------------------------------------------------------------------------

#[test]
fn fire_once_connections() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    let ci = n.connect("button", "OnTrigger", "door", |c| c.with_fire_once(true));
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    for _ in 0..3 {
        n.fire("button", "OnTrigger", None);
    }
    assert_eq!(n.names().len(), 1);
    assert!(n
        .host
        .log
        .iter()
        .any(|(c, m)| c == "IO" && m.ends_with("SKIPPED (fire_once)")));
    // test_resetting_a_fire_once_connection_re_arms_it
    let b = n.by("button");
    n.host.conn_mut(b, ci).reset();
    n.fire("button", "OnTrigger", None);
    assert_eq!(n.names().len(), 2);
}

// --- Chains, loops and fan-out ------------------------------------------------------------

#[test]
fn chains_and_fan_out() {
    // test_a_chain_runs_a_to_b_to_c_in_order
    let mut n = Net::new();
    for name in ["a", "b", "c"] {
        n.add(name, Some("is_door"));
    }
    n.connect("a", "OnFired", "b", id_conn);
    n.connect("b", "OnFired", "c", id_conn);
    relaying_handler(&mut n.io, &n.log, "door", "Fire", "OnFired");
    n.fire("a", "OnFired", None);
    assert_eq!(n.names(), ["b", "c"]);
    // test_one_output_fanning_out_reaches_every_target_in_wiring_order
    let mut n = Net::new();
    n.add("hub", Some("is_trigger"));
    for name in ["first", "second", "third"] {
        n.add(name, Some("is_door"));
        n.connect("hub", "OnTrigger", name, id_conn);
    }
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("hub", "OnTrigger", None);
    assert_eq!(n.names(), ["first", "second", "third"]);
    // test_several_sources_targeting_one_object_all_reach_it
    let mut n = Net::new();
    n.add("target", Some("is_door"));
    for name in ["s1", "s2", "s3"] {
        n.add(name, Some("is_trigger"));
        n.connect(name, "OnTrigger", "target", |c| c.with_parameter(name));
    }
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    for name in ["s1", "s2", "s3"] {
        n.fire(name, "OnTrigger", None);
    }
    let params: Vec<String> = n.log_entries().into_iter().map(|e| e.2).collect();
    assert_eq!(params, ["s1", "s2", "s3"]);
}

#[test]
fn loops() {
    // test_a_loop_broken_by_fire_once_terminates
    let mut n = Net::new();
    n.add("a", Some("is_door"));
    n.add("b", Some("is_door"));
    n.connect("a", "OnFired", "b", |c| c.with_fire_once(true));
    n.connect("b", "OnFired", "a", |c| c.with_fire_once(true));
    relaying_handler(&mut n.io, &n.log, "door", "Fire", "OnFired");
    n.fire("a", "OnFired", None);
    assert_eq!(n.names(), ["b", "a"]);
    // test_an_unbounded_loop_is_bounded_by_delays_rather_than_by_the_manager
    let mut n = Net::new();
    n.add("a", Some("is_door"));
    n.add("b", Some("is_door"));
    n.connect("a", "OnFired", "b", |c| c.with_delay(0.1));
    n.connect("b", "OnFired", "a", |c| c.with_delay(0.1));
    relaying_handler(&mut n.io, &n.log, "door", "Fire", "OnFired");
    n.fire("a", "OnFired", None);
    for _ in 0..6 {
        n.io.update(&mut n.host, 0.1);
    }
    assert_eq!(n.names(), ["b", "a", "b", "a", "b", "a"]);
    assert_eq!(n.io.pending_events().len(), 1);
}

// --- Handler failure and generic inputs ------------------------------------------------------

#[test]
fn a_handler_that_fails_does_not_stop_the_rest() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("boom", Some("is_door"));
    n.add("after", Some("is_door"));
    n.connect("button", "OnTrigger", "boom", |c| OutputConnection {
        input_name: "Explode".into(),
        ..c
    });
    n.connect("button", "OnTrigger", "after", id_conn);
    n.io.register_custom("door", "Explode", |_io, _h, _e, _p| {
        Err("handler failed on purpose".into())
    });
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    assert_eq!(n.names(), ["after"]);
    assert!(n
        .host
        .errors()
        .iter()
        .any(|m| m == "door.Explode handler failed: handler failed on purpose"));
}

#[test]
fn unregistered_and_generic_inputs() {
    // test_an_unregistered_input_falls_through_to_the_generic_handling
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("plain", None);
    n.connect("button", "OnTrigger", "plain", |c| OutputConnection {
        input_name: "NoSuchInput".into(),
        ..c
    });
    n.fire("button", "OnTrigger", None);
    assert!(n.names().is_empty());
    // test_the_generic_hide_and_show_inputs_work_without_a_registered_handler
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    let prop = n.add("prop", None);
    n.connect("button", "Off", "prop", |c| OutputConnection {
        input_name: "Hide".into(),
        ..c
    });
    n.connect("button", "On", "prop", |c| OutputConnection {
        input_name: "Show".into(),
        ..c
    });
    n.fire("button", "Off", None);
    assert_eq!(n.host.get(prop, "hidden"), Some(&Value::Bool(true)));
    n.fire("button", "On", None);
    assert_eq!(n.host.get(prop, "hidden"), Some(&Value::Bool(false)));
    // A brush whose authored hidden flag changed asks for a collision rebuild.
    assert_eq!(n.host.collision_dirty, 2);
    // SetTint / ClearTint
    n.connect("button", "Tint", "prop", |c| OutputConnection {
        input_name: "SetTint".into(),
        parameter: "300 -5 12".into(),
        ..c
    });
    n.fire("button", "Tint", None);
    assert_eq!(
        n.host.get(prop, "tint"),
        Some(&fio_json::parse("[255, 0, 12]").unwrap())
    );
}

#[test]
fn manager_wiring() {
    // test_a_manager_with_no_entity_finder_does_not_raise
    let mut n = Net::new();
    n.host.no_finder = true;
    n.add("button", Some("is_trigger"));
    n.connect("button", "OnTrigger", "door", |c| OutputConnection {
        input_name: "Open".into(),
        ..c
    });
    n.fire("button", "OnTrigger", None);
    assert!(n
        .host
        .errors()
        .contains(&"I/O: No entity finder set!".to_string()));
    // test_handlers_are_keyed_case_insensitively
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", |c| OutputConnection {
        input_name: "fire".into(),
        ..c
    });
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.fire("button", "OnTrigger", None);
    assert_eq!(n.names(), ["door"]);
}

#[test]
fn undeclared_outputs_are_reported() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.fire("button", "OnPushed", None);
    assert!(n
        .host
        .errors()
        .contains(&"I/O: button fired 'OnPushed', which trigger entities do not declare — no designer can wire it".to_string()));
    n.host.log.clear();
    n.fire("button", "OnTrigger", None);
    assert!(n.host.errors().is_empty());
}

#[test]
fn io_disabled_entities_neither_fire_nor_receive() {
    let mut n = Net::new();
    let b = n.add("button", Some("is_trigger"));
    let d = n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", id_conn);
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.host.set_prop(d, "io_enabled", Value::Bool(false));
    n.fire("button", "OnTrigger", None);
    assert!(n.names().is_empty());
    n.host.set_prop(d, "io_enabled", Value::Bool(true));
    n.host.set_prop(b, "io_enabled", Value::Bool(false));
    n.fire("button", "OnTrigger", None);
    assert!(n.names().is_empty());
}

#[test]
fn clip_and_nodraw_take_hide_and_show_alone() {
    // tests/io/test_clip_nodraw_io.py, dispatcher half
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    let clip = n.add("clip", None);
    n.host.ents[clip.0 as usize].solid_tool = Some("clip");
    n.connect("button", "Off", "clip", |c| OutputConnection {
        input_name: "Disable".into(),
        ..c
    });
    n.connect("button", "Hide", "clip", |c| OutputConnection {
        input_name: "Hide".into(),
        ..c
    });
    n.fire("button", "Off", None);
    assert_eq!(n.host.get(clip, "disabled"), None);
    assert!(n
        .host
        .log
        .iter()
        .any(|(_, m)| m == "A clip brush accepts only Hide and Show, not Disable: ignored"));
    n.fire("button", "Hide", None);
    assert_eq!(n.host.get(clip, "hidden"), Some(&Value::Bool(true)));
}

#[test]
fn foreign_outputs_are_delivered_at_the_next_update() {
    let mut n = Net::new();
    let b = n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.connect("button", "OnTrigger", "door", id_conn);
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    n.io.queue_foreign_output(fio_logic::ForeignOutput {
        source: b,
        output_name: "OnTrigger".into(),
        value: None,
        activator: None,
    });
    assert!(n.names().is_empty());
    n.io.update(&mut n.host, 0.0);
    assert_eq!(n.names(), ["door"]);
}

#[test]
fn cancel_pending_during_an_update_does_not_stop_the_iterated_list() {
    // A delayed event delivers CancelPending to a relay; Python's update()
    // goes on iterating the list it started with and then *replaces* the
    // queue with what it kept, so the cancelled events survive. Faithful.
    let mut io = IoManager::new();
    fio_logic::register_all_input_handlers(&mut io);
    let mut host = MockHost::new();
    let log = new_log();
    let relay = host.relay("relay", &[]);
    let sink = host.brush("sink", &[]);
    let killer = host.brush("killer", &[("is_trigger", Value::Bool(true))]);
    recording_handler(&mut io, &log, "brush", "Fire");
    host.add_conn(
        relay,
        OutputConnection::new("OnTrigger", "sink", "Fire").with_delay(1.0),
    );
    host.add_conn(
        killer,
        OutputConnection::new("OnTrigger", "relay", "CancelPending").with_delay(0.5),
    );
    send(&mut io, &mut host, relay, "Trigger", "");
    io.fire_output(&mut host, killer, "OnTrigger", None, None);
    // Outside an update, CancelPending works.
    let mut io2 = IoManager::new();
    fio_logic::register_all_input_handlers(&mut io2);
    send(&mut io2, &mut host, relay, "Trigger", "");
    send(&mut io2, &mut host, relay, "CancelPending", "");
    assert!(io2.pending_events().is_empty());
    // Inside one, it does not.
    io.update(&mut host, 0.6);
    assert_eq!(
        io.pending_events().len(),
        1,
        "the relay's event survived the cancel"
    );
    io.update(&mut host, 0.6);
    assert_eq!(names(&log), ["sink"]);
    let _ = sink;
}

// --- tests/io/test_io_zero_delay_loops.py -------------------------------------------------------

fn loop_net() -> (Net, Log) {
    let mut n = Net::new();
    let calls = new_log();
    relaying_handler(&mut n.io, &calls, "door", "Fire", "OnFired");
    (n, calls)
}

fn fire_input(n: &mut Net, name: &str) {
    let e = n.by(name);
    send(&mut n.io, &mut n.host, e, "Fire", "");
}

fn loop_errors(n: &Net) -> Vec<String> {
    n.host
        .errors()
        .into_iter()
        .filter(|m| m.contains("zero-delay loop"))
        .collect()
}

#[test]
fn a_zero_delay_cycle_is_stopped_at_the_depth_limit() {
    let (mut n, calls) = loop_net();
    n.add("a", Some("is_door"));
    n.add("b", Some("is_door"));
    n.connect("a", "OnFired", "b", id_conn);
    n.connect("b", "OnFired", "a", id_conn);
    fire_input(&mut n, "a");
    assert_eq!(calls.lock().unwrap().len(), MAX_CHAIN_DEPTH);
    let errs = loop_errors(&n);
    assert_eq!(errs.len(), 1);
    assert!(
        errs[0].contains("a.Fire") && errs[0].contains("b.Fire"),
        "{}",
        errs[0]
    );
    assert!(!n.host.errors().iter().any(|m| m.contains("handler failed")));
}

#[test]
fn a_cycle_with_fan_out_returns() {
    let (mut n, calls) = loop_net();
    n.add("a", Some("is_door"));
    n.add("b", Some("is_door"));
    for _ in 0..2 {
        n.connect("a", "OnFired", "b", id_conn);
        n.connect("b", "OnFired", "a", id_conn);
    }
    fire_input(&mut n, "a");
    assert_eq!(calls.lock().unwrap().len(), MAX_CHAIN_DEPTH);
    assert_eq!(loop_errors(&n).len(), 1);
}

#[test]
fn an_entity_wired_to_itself_is_stopped_too() {
    let (mut n, calls) = loop_net();
    n.add("a", Some("is_door"));
    n.connect("a", "OnFired", "a", id_conn);
    fire_input(&mut n, "a");
    assert_eq!(calls.lock().unwrap().len(), MAX_CHAIN_DEPTH);
    assert_eq!(loop_errors(&n).len(), 1);
}

#[test]
fn unrelated_io_still_works_after_a_loop_was_stopped() {
    let (mut n, calls) = loop_net();
    for name in ["a", "b", "c", "d"] {
        n.add(name, Some("is_door"));
    }
    n.connect("a", "OnFired", "b", id_conn);
    n.connect("b", "OnFired", "a", id_conn);
    n.connect("c", "OnFired", "d", id_conn);
    fire_input(&mut n, "a");
    calls.lock().unwrap().clear();
    fire_input(&mut n, "c");
    assert_eq!(names(&calls), ["c", "d"]);
    assert_eq!(n.io.chain_depth(), 0);
    assert!(!n.io.chain_aborted());
    assert_eq!(loop_errors(&n).len(), 1);
}

#[test]
fn a_stopped_loop_queues_nothing_more_on_its_way_out() {
    let (mut n, _calls) = loop_net();
    for name in ["a", "b", "late"] {
        n.add(name, Some("is_door"));
    }
    n.connect("a", "OnFired", "b", id_conn);
    n.connect("b", "OnFired", "a", id_conn);
    n.connect("b", "OnFired", "late", |c| c.with_delay(1.0));
    fire_input(&mut n, "a");
    assert!(n.io.pending_events().is_empty());
}

#[test]
fn a_long_finite_chain_below_the_limit_is_delivered_whole() {
    let (mut n, calls) = loop_net();
    let names_: Vec<String> = (0..MAX_CHAIN_DEPTH).map(|i| format!("n{i}")).collect();
    for name in &names_ {
        n.add(name, Some("is_door"));
    }
    for w in names_.windows(2) {
        n.connect(&w[0], "OnFired", &w[1], id_conn);
    }
    fire_input(&mut n, &names_[0]);
    assert_eq!(names(&calls), names_);
    assert!(loop_errors(&n).is_empty());
}

#[test]
fn a_handler_failure_inside_a_chain_does_not_leak_depth() {
    let mut n = Net::new();
    n.add("a", Some("is_door"));
    n.add("b", Some("is_door"));
    n.connect("a", "OnFired", "b", id_conn);
    n.io.register_custom("door", "Fire", |io, host, e, _p| {
        if host.props(e).unwrap().get("name").unwrap().as_str() == Some("b") {
            return Err("boom".into());
        }
        io.fire_output(host, e, "OnFired", None, None);
        Ok(())
    });
    for _ in 0..MAX_CHAIN_DEPTH * 2 {
        fire_input(&mut n, "a");
    }
    assert_eq!(n.io.chain_depth(), 0);
    assert!(loop_errors(&n).is_empty());
}

#[test]
fn delayed_loops_run_indefinitely() {
    // test_a_delayed_loop_is_a_timer_and_runs_indefinitely
    let (mut n, calls) = loop_net();
    n.add("a", Some("is_door"));
    n.add("b", Some("is_door"));
    n.connect("a", "OnFired", "b", |c| c.with_delay(0.1));
    n.connect("b", "OnFired", "a", |c| c.with_delay(0.1));
    fire_input(&mut n, "a");
    let laps = MAX_CHAIN_DEPTH * 3;
    for _ in 0..laps {
        n.io.update(&mut n.host, 0.1);
    }
    assert_eq!(calls.lock().unwrap().len(), laps + 1);
    assert!(loop_errors(&n).is_empty());
    // test_a_loop_with_one_zero_delay_lap_per_tick_keeps_running
    let (mut n, calls) = loop_net();
    for name in ["a", "b", "c"] {
        n.add(name, Some("is_door"));
    }
    n.connect("a", "OnFired", "b", id_conn);
    n.connect("b", "OnFired", "c", id_conn);
    n.connect("c", "OnFired", "a", |c| c.with_delay(0.1));
    fire_input(&mut n, "a");
    for _ in 0..MAX_CHAIN_DEPTH * 2 {
        n.io.update(&mut n.host, 0.1);
    }
    assert_eq!(calls.lock().unwrap().len(), 3 * (MAX_CHAIN_DEPTH * 2 + 1));
    assert!(loop_errors(&n).is_empty());
}

#[test]
fn the_limit_is_deep_enough_and_reset_clears_the_guard() {
    const { assert!(32 <= MAX_CHAIN_DEPTH && MAX_CHAIN_DEPTH <= 128) };
    let mut io = IoManager::new();
    io.reset();
    assert_eq!(io.chain_depth(), 0);
    assert!(!io.chain_aborted());
}

// --- the console's words (Rust only) ---------------------------------------------------

#[test]
fn explained_lines_say_the_value_who_and_why_not() {
    let mut n = Net::new();
    n.add("button", Some("is_trigger"));
    n.add("door", Some("is_door"));
    n.add("walker", None);
    n.connect("button", "OnTrigger", "door", |c| c);
    recording_handler(&mut n.io, &n.log, "door", "Fire");
    let (b, w) = (n.by("button"), n.by("walker"));
    let said = |n: &mut Net| {
        std::mem::take(&mut n.host.log)
            .into_iter()
            .filter(|(c, _)| c == "IO")
            .map(|(_, m)| m)
            .collect::<Vec<_>>()
    };
    n.io.fire_output(&mut n.host, b, "OnTrigger", Some("5"), Some(w));
    assert_eq!(
        said(&mut n),
        ["button.OnTrigger -> door.Fire"],
        "Python's words"
    );
    n.io.explain = true;
    n.io.fire_output(&mut n.host, b, "OnTrigger", Some("5"), Some(w));
    assert_eq!(
        said(&mut n),
        ["button.OnTrigger -> door.Fire = 5 by walker"]
    );
    let d = n.by("door");
    n.io.deliver_input(&mut n.host, d, "door", "Opne", "", None, "", "");
    assert_eq!(
        said(&mut n),
        ["door.Opne: nothing done, a door has no such input"]
    );
}

// --- What one map may ask of the machine (Rust only) ---------------------------------------------

/// Two wires from each of thirty to the next: 2^30 deliveries, and never
/// deep enough for the loop guard.
#[test]
fn a_chain_that_branches_at_every_step_comes_to_an_end() {
    let (mut n, calls) = loop_net();
    let named: Vec<String> = (0..30).map(|i| format!("n{i}")).collect();
    for name in &named {
        n.add(name, Some("is_door"));
    }
    for w in named.windows(2) {
        n.connect(&w[0], "OnFired", &w[1], id_conn);
        n.connect(&w[0], "OnFired", &w[1], id_conn);
    }
    fire_input(&mut n, "n0");
    assert_eq!(
        calls.lock().unwrap().len(),
        fio_logic::manager::MAX_DELIVERIES
    );
    let told = |n: &Net| {
        n.host
            .errors()
            .iter()
            .filter(|m| m.contains("in one tick"))
            .count()
    };
    assert_eq!((told(&n), n.io.chain_depth()), (1, 0));
    // The next tick is another matter.
    n.io.update(&mut n.host, 0.1);
    calls.lock().unwrap().clear();
    fire_input(&mut n, "n29");
    assert_eq!(calls.lock().unwrap().len(), 1);
    assert_eq!(told(&n), 1);
}

/// A value sent back doubled, tick after tick, is gigabytes within a second.
#[test]
fn a_value_that_doubles_round_a_loop_stops_growing() {
    let mut n = Net::new();
    n.add("a", Some("is_door"));
    n.connect("a", "OnFired", "a", |c| {
        c.with_delay(0.1).with_parameter("{value}{value}")
    });
    let longest = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = longest.clone();
    n.io.register_custom("door", "Fire", move |io, host, e, p| {
        seen.fetch_max(p.len(), std::sync::atomic::Ordering::Relaxed);
        io.fire_output(host, e, "OnFired", Some(p), None);
        Ok(())
    });
    let e = n.by("a");
    send(&mut n.io, &mut n.host, e, "Fire", "é");
    for _ in 0..26 {
        n.io.update(&mut n.host, 0.1);
    }
    assert_eq!(
        longest.load(std::sync::atomic::Ordering::Relaxed),
        fio_logic::manager::MAX_VALUE
    );
}

/// Each delayed wire waits twice for each that came: too many are not kept.
#[test]
fn delayed_inputs_that_multiply_stop_multiplying() {
    let (mut n, _calls) = loop_net();
    n.add("a", Some("is_door"));
    for _ in 0..8 {
        n.connect("a", "OnFired", "a", |c| c.with_delay(0.1));
    }
    fire_input(&mut n, "a");
    for _ in 0..7 {
        n.io.update(&mut n.host, 0.11);
    }
    assert!(n.io.pending_events().len() <= fio_logic::manager::MAX_PENDING);
}

// --- Rust only: what waits is not looked at -----------------------------------------------------

#[test]
fn a_delayed_input_is_looked_at_when_it_is_due_and_not_before() {
    let mut io = IoManager::new();
    fio_logic::register_all_input_handlers(&mut io);
    let mut host = MockHost::new();
    let log = new_log();
    let relay = host.relay("relay", &[]);
    host.brush("sink", &[]);
    host.brush("other", &[]);
    recording_handler(&mut io, &log, "brush", "Fire");
    for i in 0..500 {
        host.add_conn(
            relay,
            OutputConnection::new("OnTrigger", "sink", "Fire").with_delay(100.0 + f64::from(i)),
        );
    }
    host.add_conn(
        relay,
        OutputConnection::new("OnTrigger", "other", "Fire").with_delay(1.0),
    );
    send(&mut io, &mut host, relay, "Trigger", "");
    for _ in 0..90 {
        io.update(&mut host, 0.01);
    }
    assert_eq!((io.looked, io.pending_events().len()), (0, 501));
    io.update(&mut host, 0.2);
    assert_eq!((io.looked, names(&log)), (1, vec!["other".to_string()]));
    // Sent and cancelled over and over, they do not pile up; and those of the
    // rest that are due at one update come in the order they were sent.
    for _ in 0..50 {
        send(&mut io, &mut host, relay, "Trigger", "");
        send(&mut io, &mut host, relay, "CancelPending", "");
    }
    assert!(io.pending_events().is_empty());
    let looked = io.looked;
    io.update(&mut host, 1e6);
    assert!(io.looked - looked <= 64, "{}", io.looked - looked);
    assert_eq!(names(&log), ["other"]);
}
