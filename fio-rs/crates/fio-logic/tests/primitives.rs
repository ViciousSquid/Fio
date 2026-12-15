//! Ports of tests/logic/test_logic_primitives.py (relay, gate, timer) and
//! tests/logic/test_logic_composition.py (whole chains).

mod common;

use common::*;
use fio_json::Value;
use fio_logic::values::same_value;
use fio_logic::{register_all_input_handlers, EntityRef, IoManager, OutputConnection, StateValue as V};

fn t() -> Value {
    Value::Bool(true)
}

/// `World()`: the production handlers plus a recording `brush.Fire` sink.
struct World {
    io: IoManager,
    host: MockHost,
    log: Log,
    sink: EntityRef,
}

impl World {
    fn new() -> Self {
        let mut io = IoManager::new();
        register_all_input_handlers(&mut io);
        let log = new_log();
        recording_handler(&mut io, &log, "brush", "fire");
        let mut host = MockHost::new();
        let sink = host.brush("sink", &[]);
        World { io, host, log, sink }
    }
    fn wire_to_sink(&mut self, source: EntityRef, output: &str) {
        let sink = self.sink;
        self.host.connect(source, output, sink, "Fire", true);
    }
    fn send(&mut self, e: EntityRef, input: &str, param: &str) {
        send(&mut self.io, &mut self.host, e, input, param);
    }
    fn hits(&self) -> usize {
        self.log.lock().unwrap().len()
    }
    fn timers(&mut self, timers: &[EntityRef], delta: f64) {
        self.io.update_logic_timers(&mut self.host, timers, delta);
    }
}

// --- LogicRelay ------------------------------------------------------------------------

#[test]
fn relays() {
    // test_a_relay_routes_its_trigger_on
    let mut w = World::new();
    let r = w.host.relay("relay", &[]);
    w.wire_to_sink(r, "OnTrigger");
    w.send(r, "Trigger", "");
    assert_eq!(w.hits(), 1);
    // test_a_disabled_relay_routes_nothing
    let mut w = World::new();
    let r = w.host.relay("relay", &[]);
    w.wire_to_sink(r, "OnTrigger");
    w.send(r, "Disable", "");
    w.send(r, "Trigger", "");
    assert_eq!(w.hits(), 0);
    // test_enable_puts_a_disabled_relay_back
    let mut w = World::new();
    let r = w.host.relay("relay", &[("disabled", t())]);
    w.wire_to_sink(r, "OnTrigger");
    w.send(r, "Enable", "");
    w.send(r, "Trigger", "");
    assert_eq!(w.hits(), 1);
    // test_toggle_flips_the_enabled_state
    let mut w = World::new();
    let r = w.host.relay("relay", &[]);
    w.wire_to_sink(r, "OnTrigger");
    w.send(r, "Toggle", "");
    w.send(r, "Trigger", "");
    assert_eq!(w.hits(), 0);
    w.send(r, "Toggle", "");
    w.send(r, "Trigger", "");
    assert_eq!(w.hits(), 1);
}

#[test]
fn fire_once_relays_and_parameters() {
    // test_a_fire_once_relay_fires_once
    let mut w = World::new();
    let r = w.host.relay("relay", &[("fire_once", t())]);
    w.wire_to_sink(r, "OnTrigger");
    for _ in 0..5 {
        w.send(r, "Trigger", "");
    }
    assert_eq!(w.hits(), 1);
    // test_reset_re_arms_a_fire_once_relay
    let mut w = World::new();
    let r = w.host.relay("relay", &[("fire_once", t())]);
    w.wire_to_sink(r, "OnTrigger");
    w.send(r, "Trigger", "");
    w.send(r, "Reset", "");
    w.send(r, "Trigger", "");
    assert_eq!(w.hits(), 2);
    // test_a_relay_passes_its_parameter_through
    let mut w = World::new();
    let r = w.host.relay("relay", &[]);
    w.wire_to_sink(r, "OnTrigger");
    w.send(r, "Trigger", "payload");
    assert_eq!(*w.log.lock().unwrap(), vec![("sink".to_string(), "fire".to_string(), "payload".to_string())]);
}

#[test]
fn ten_real_entities_forward_a_signal_to_the_end() {
    let mut w = World::new();
    let mut chain: Vec<EntityRef> = (0..9).map(|i| w.host.relay(&format!("signal_relay_{i}"), &[])).collect();
    let detector = w.host.logic_state("signal_detector", &[("store_name", s("ten_entity_signal"))]);
    chain.push(detector);
    for pair in chain.windows(2) {
        let input = if pair[1] == detector { "SetValue" } else { "Trigger" };
        w.host.connect(pair[0], "OnTrigger", pair[1], input, true);
    }
    w.send(chain[0], "Trigger", "signal=arrived");
    assert!(matches!(w.host.store(detector).get_value("signal"), Some(V::Str(s)) if s == "arrived"));
}

#[test]
fn cancelpending_drops_a_relays_delayed_events() {
    let mut w = World::new();
    let r = w.host.relay("relay", &[]);
    let sink = w.sink;
    let i = w.host.connect(r, "OnTrigger", sink, "Fire", true);
    w.host.conn_mut(r, i).delay = 1.0;
    w.send(r, "Trigger", "");
    w.send(r, "CancelPending", "");
    w.io.update(&mut w.host, 2.0);
    assert_eq!(w.hits(), 0);
}

// --- LogicGate ----------------------------------------------------------------------------

fn gate(w: &mut World, logic_type: &str, sources: usize) -> EntityRef {
    let g = w.host.gate("gate", logic_type);
    for i in 0..sources {
        let sw = w.host.brush(&format!("switch{i}"), &[("is_trigger", t())]);
        let c = OutputConnection::new("OnTrigger", "gate", "Trigger").with_parameter(&format!("s{i}")).with_target_id(&w.host.id(g));
        w.host.add_conn(sw, c);
    }
    w.wire_to_sink(g, "OnTrigger");
    g
}

#[test]
fn and_gates() {
    let mut w = World::new();
    let g = gate(&mut w, "AND", 2);
    w.send(g, "Trigger", "s0");
    assert_eq!(w.hits(), 0, "an AND gate fired on one of two signals");
    w.send(g, "Trigger", "s1");
    assert_eq!(w.hits(), 1);
    // test_an_and_gate_wired_by_uuid_counts_its_inputs
    let mut w = World::new();
    let g = gate(&mut w, "AND", 3);
    w.send(g, "Trigger", "s0");
    w.send(g, "Trigger", "s1");
    assert_eq!(w.hits(), 0);
    w.send(g, "Trigger", "s2");
    assert_eq!(w.hits(), 1);
}

#[test]
fn other_gate_types() {
    let mut w = World::new();
    let g = gate(&mut w, "OR", 2);
    w.send(g, "Trigger", "s0");
    assert_eq!(w.hits(), 1);
    let mut w = World::new();
    let g = gate(&mut w, "XOR", 2);
    w.send(g, "Trigger", "s0");
    assert_eq!(w.hits(), 1);
    w.send(g, "Trigger", "s1");
    assert_eq!(w.hits(), 1);
    let mut w = World::new();
    let g = gate(&mut w, "NAND", 2);
    w.send(g, "Trigger", "s0");
    assert_eq!(w.hits(), 1);
    w.send(g, "Trigger", "s1");
    assert_eq!(w.hits(), 1);
    let mut w = World::new();
    let g = gate(&mut w, "NOR", 2);
    w.send(g, "Evaluate", "");
    assert_eq!(w.hits(), 1);
    w.send(g, "Trigger", "s0");
    assert_eq!(w.hits(), 1);
    // an unknown type is treated as OR, and says so
    let mut w = World::new();
    let g = gate(&mut w, "MAYBE", 2);
    w.send(g, "Trigger", "s0");
    assert_eq!(w.hits(), 1);
    assert!(w.host.errors().iter().any(|m| m.contains("unknown type 'MAYBE'")));
}

#[test]
fn gate_signals() {
    // test_trigger_asserts_idempotently
    let mut w = World::new();
    let g = gate(&mut w, "AND", 2);
    w.send(g, "Trigger", "s0");
    w.send(g, "Trigger", "s0");
    w.send(g, "Trigger", "s1");
    assert_eq!(w.hits(), 1);
    // test_clearinput_de_asserts
    let mut w = World::new();
    let g = gate(&mut w, "AND", 2);
    w.send(g, "Trigger", "s0");
    w.send(g, "ClearInput", "s0");
    w.send(g, "Trigger", "s1");
    assert_eq!(w.hits(), 0);
    // test_toggleinput_keeps_the_old_flip_behaviour
    let mut w = World::new();
    let g = gate(&mut w, "AND", 2);
    w.send(g, "ToggleInput", "s0");
    w.send(g, "ToggleInput", "s0");
    w.send(g, "Trigger", "s1");
    assert_eq!(w.hits(), 0);
    // test_reset_clears_every_signal
    let mut w = World::new();
    let g = gate(&mut w, "AND", 2);
    w.send(g, "Trigger", "s0");
    w.send(g, "Reset", "");
    w.send(g, "Trigger", "s1");
    assert_eq!(w.hits(), 0);
    // test_a_disabled_gate_ignores_signals
    let mut w = World::new();
    let g = gate(&mut w, "OR", 2);
    w.send(g, "Disable", "");
    w.send(g, "Trigger", "s0");
    assert_eq!(w.hits(), 0);
    // test_a_failing_gate_fires_onfalse
    let mut w = World::new();
    let g = gate(&mut w, "AND", 2);
    let sink = w.sink;
    w.host.connect(g, "OnFalse", sink, "Fire", true);
    w.send(g, "Trigger", "s0");
    assert_eq!(*w.log.lock().unwrap(), vec![("sink".to_string(), "fire".to_string(), String::new())]);
}

#[test]
fn two_gates_keep_separate_signals() {
    let mut w = World::new();
    let first = w.host.gate("gate", "OR");
    let second = w.host.gate("gate", "OR");
    w.host.set_prop(second, "id", s("second-gate-uuid"));
    w.send(first, "Trigger", "a");
    let k1 = w.host.id(first);
    assert_eq!(w.io.gate_inputs[&k1].iter().cloned().collect::<Vec<_>>(), ["a"]);
    assert!(!w.io.gate_inputs.contains_key(&w.host.id(second)));
}

#[test]
fn unnamed_signals_from_different_sources_are_different_signals() {
    let mut w = World::new();
    let g = w.host.gate("gate", "AND");
    let mut switches = Vec::new();
    for i in 0..2 {
        let sw = w.host.brush(&format!("switch{i}"), &[("is_trigger", t())]);
        w.host.connect(sw, "OnTrigger", g, "Trigger", true);
        switches.push(sw);
    }
    w.wire_to_sink(g, "OnTrigger");
    w.io.fire_output(&mut w.host, switches[0], "OnTrigger", None, None);
    assert_eq!(w.hits(), 0);
    w.io.fire_output(&mut w.host, switches[1], "OnTrigger", None, None);
    assert_eq!(w.hits(), 1);
}

// --- LogicTimer ------------------------------------------------------------------------------

#[test]
fn timers_fire_repeat_and_stop() {
    // test_a_timer_fires_when_its_interval_elapses
    let mut w = World::new();
    let tm = w.host.timer("timer", &[("interval", Value::Float(1.0))]);
    w.wire_to_sink(tm, "OnTimer");
    w.send(tm, "Enable", "");
    w.timers(&[tm], 0.5);
    assert_eq!(w.hits(), 0);
    w.timers(&[tm], 0.6);
    assert_eq!(w.hits(), 1);
    // test_a_timer_repeats
    let mut w = World::new();
    let tm = w.host.timer("timer", &[]);
    w.wire_to_sink(tm, "OnTimer");
    w.send(tm, "Start", "");
    for _ in 0..3 {
        w.timers(&[tm], 1.0);
    }
    assert_eq!(w.hits(), 3);
    // test_a_one_shot_timer_stops_itself
    let mut w = World::new();
    let tm = w.host.timer("timer", &[("one_shot", t())]);
    w.wire_to_sink(tm, "OnTimer");
    w.send(tm, "Enable", "");
    for _ in 0..4 {
        w.timers(&[tm], 1.0);
    }
    assert_eq!(w.hits(), 1);
    assert_eq!(w.host.get(tm, "timer_enabled"), Some(&Value::Bool(false)));
    // test_a_one_shot_timer_announces_that_it_finished
    let mut w = World::new();
    let tm = w.host.timer("timer", &[("one_shot", t())]);
    w.wire_to_sink(tm, "OnFinished");
    w.send(tm, "Enable", "");
    w.timers(&[tm], 1.0);
    assert_eq!(w.hits(), 1);
    // test_a_stopped_timer_does_not_fire
    let mut w = World::new();
    let tm = w.host.timer("timer", &[]);
    w.wire_to_sink(tm, "OnTimer");
    w.send(tm, "Enable", "");
    w.send(tm, "Stop", "");
    w.timers(&[tm], 5.0);
    assert_eq!(w.hits(), 0);
}

#[test]
fn timer_inputs() {
    // test_firetimer_fires_immediately
    let mut w = World::new();
    let tm = w.host.timer("timer", &[("interval", Value::Float(100.0))]);
    w.wire_to_sink(tm, "OnTimer");
    w.send(tm, "FireTimer", "");
    assert_eq!(w.hits(), 1);
    // test_resettimer_puts_the_countdown_back
    let mut w = World::new();
    let tm = w.host.timer("timer", &[]);
    w.wire_to_sink(tm, "OnTimer");
    w.send(tm, "Enable", "");
    w.timers(&[tm], 0.9);
    w.send(tm, "ResetTimer", "");
    w.timers(&[tm], 0.9);
    assert_eq!(w.hits(), 0);
    // test_settime_changes_the_interval
    let mut w = World::new();
    let tm = w.host.timer("timer", &[("interval", Value::Float(10.0))]);
    w.wire_to_sink(tm, "OnTimer");
    w.send(tm, "SetTime", "0.5");
    w.send(tm, "Enable", "");
    w.timers(&[tm], 0.6);
    assert_eq!(w.hits(), 1);
    // SetTime refuses non-finite values and floors at 0.01
    w.send(tm, "SetTime", "inf");
    assert_eq!(w.host.get(tm, "interval"), Some(&Value::Float(0.5)));
    w.send(tm, "SetTime", "-3");
    assert_eq!(w.host.get(tm, "interval"), Some(&Value::Float(0.01)));
}

#[test]
fn timer_state_is_filed_under_the_uuid() {
    let mut w = World::new();
    let tm = w.host.timer("timer", &[]);
    w.send(tm, "Enable", "");
    let keys: Vec<String> = w.io.timing.timer_keys().map(str::to_string).collect();
    assert_eq!(keys, [w.host.id(tm)]);
    // test_a_level_of_disabled_timers_does_no_work
    let mut w = World::new();
    let timers: Vec<EntityRef> = (0..50).map(|i| w.host.timer(&format!("t{i}"), &[])).collect();
    w.timers(&timers, 1.0);
    assert_eq!(w.io.timing.timer_keys().count(), 0);
}

#[test]
fn start_on_timers_and_the_screen_timer() {
    let mut w = World::new();
    let tm = w.host.timer("timer", &[("start_on", t()), ("interval", Value::Float(2.0)), ("show_on_screen", t()), ("screen_text", s("Hurry"))]);
    w.io.init_logic_timers(&mut w.host, &[tm]);
    assert_eq!(w.host.get(tm, "timer_enabled"), Some(&Value::Bool(true)));
    w.timers(&[tm], 0.5);
    assert_eq!(w.io.screen_timer(&w.host, &[tm]), Some((0.5, -1.0, "Hurry".to_string())));
    w.timers(&[tm], 1.5);
    assert_eq!(w.io.screen_timer(&w.host, &[tm]), Some((2.0, 2.0, "Hurry".to_string())));
}

// --- tests/logic/test_logic_composition.py ------------------------------------------------------

/// `Level()`: production handlers, a recording door Open and spawner Spawn.
fn level() -> (IoManager, MockHost, Log) {
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let log = new_log();
    recording_handler(&mut io, &log, "door", "open");
    recording_handler(&mut io, &log, "logic_spawner", "spawn");
    (io, MockHost::new(), log)
}

#[test]
fn killing_five_monsters_opens_a_door() {
    let (mut io, mut host, opened) = level();
    let state = host.logic_state("state", &[("store_name", s("world"))]);
    let door = host.brush("vault", &[("is_door", t())]);
    let monsters: Vec<EntityRef> = (0..5).map(|i| host.thing("monster", &format!("mon{i}"), &[])).collect();
    for &m in &monsters {
        let c = OutputConnection::new("OnDeath", "state", "Increment").with_parameter("killed").with_target_id(&host.id(state));
        host.add_conn(m, c);
    }
    let c = OutputConnection::new("OnValueChanged", "state", "Compare").with_parameter("killed>=5").with_target_id(&host.id(state));
    host.add_conn(state, c);
    host.connect(state, "OnTrue", door, "Open", true);
    for &m in &monsters[..4] {
        io.fire_output(&mut host, m, "OnDeath", None, None);
    }
    assert!(names(&opened).is_empty());
    io.fire_output(&mut host, monsters[4], "OnDeath", None, None);
    assert_eq!(names(&opened), ["vault"]);
    assert!(matches!(host.store(state).get_value("killed"), Some(V::Int(5))));
}

#[test]
fn a_fire_once_relay_makes_the_counter_one_shot() {
    let (mut io, mut host, opened) = level();
    let state = host.logic_state("state", &[("store_name", s("world"))]);
    let door = host.brush("vault", &[("is_door", t())]);
    let relay = host.relay("once", &[("fire_once", t())]);
    let monster = host.thing("monster", "mon", &[]);
    host.add_conn(monster, OutputConnection::new("OnDeath", "state", "Increment").with_parameter("killed").with_target_id(&host.id(state)));
    host.add_conn(state, OutputConnection::new("OnValueChanged", "state", "Compare").with_parameter("killed>=2").with_target_id(&host.id(state)));
    host.connect(state, "OnTrue", relay, "Trigger", true);
    host.connect(relay, "OnTrigger", door, "Open", true);
    for _ in 0..5 {
        io.fire_output(&mut host, monster, "OnDeath", None, None);
    }
    assert_eq!(names(&opened), ["vault"]);
}

#[test]
fn locked_door_and_missing_key() {
    let (mut io, mut host, opened) = level();
    let state = host.logic_state("state", &[("store_name", s("world"))]);
    let switch = host.brush("switch", &[("is_trigger", t())]);
    let use_ = host.brush("door_use", &[("is_trigger", t())]);
    let door = host.brush("gate", &[("is_door", t())]);
    host.add_conn(switch, OutputConnection::new("OnTrigger", "state", "SetValue").with_parameter("door_unlocked=true").with_target_id(&host.id(state)));
    host.add_conn(use_, OutputConnection::new("OnTrigger", "state", "Compare").with_parameter("door_unlocked==true").with_target_id(&host.id(state)));
    host.connect(state, "OnTrue", door, "Open", true);
    io.fire_output(&mut host, use_, "OnTrigger", None, None);
    assert!(names(&opened).is_empty());
    io.fire_output(&mut host, switch, "OnTrigger", None, None);
    io.fire_output(&mut host, use_, "OnTrigger", None, None);
    assert_eq!(names(&opened), ["gate"]);
    // test_using_the_door_before_the_key_exists_reports_a_missing_key
    let (mut io, mut host, opened) = level();
    let state = host.logic_state("state", &[("store_name", s("world2"))]);
    let use_ = host.brush("door_use", &[("is_trigger", t())]);
    let alarm = host.brush("alarm", &[("is_door", t())]);
    host.add_conn(use_, OutputConnection::new("OnTrigger", "state", "Compare").with_parameter("door_unlocked==true").with_target_id(&host.id(state)));
    host.connect(state, "OnKeyNotFound", alarm, "Open", true);
    io.fire_output(&mut host, use_, "OnTrigger", None, None);
    assert_eq!(names(&opened), ["alarm"]);
}

#[test]
fn two_switches_and_a_gate_open_a_door() {
    let (mut io, mut host, opened) = level();
    let state = host.logic_state("state", &[("store_name", s("world"))]);
    let g = host.gate("both", "AND");
    let door = host.brush("gate_door", &[("is_door", t())]);
    let a = host.brush("switch_a", &[("is_trigger", t())]);
    let b = host.brush("switch_b", &[("is_trigger", t())]);
    let sid = host.id(state);
    let gid = host.id(g);
    host.add_conn(a, OutputConnection::new("OnTrigger", "state", "SetValue").with_parameter("switch_a=true").with_target_id(&sid));
    host.add_conn(b, OutputConnection::new("OnTrigger", "state", "SetValue").with_parameter("switch_b=true").with_target_id(&sid));
    host.add_conn(a, OutputConnection::new("OnTrigger", "both", "Trigger").with_parameter("a").with_target_id(&gid));
    host.add_conn(b, OutputConnection::new("OnTrigger", "both", "Trigger").with_parameter("b").with_target_id(&gid));
    host.connect(g, "OnTrigger", door, "Open", true);
    io.fire_output(&mut host, a, "OnTrigger", None, None);
    assert!(names(&opened).is_empty());
    io.fire_output(&mut host, b, "OnTrigger", None, None);
    assert_eq!(names(&opened), ["gate_door"]);
    assert!(same_value(host.store(state).get_value("switch_a").unwrap(), &V::Bool(true)));
    assert!(same_value(host.store(state).get_value("switch_b").unwrap(), &V::Bool(true)));
}

#[test]
fn a_gate_counts_connections_not_sources_or_other_inputs() {
    let (mut io, mut host, opened) = level();
    let g = host.gate("both", "AND");
    let door = host.brush("gate_door", &[("is_door", t())]);
    let panel = host.brush("panel", &[("is_trigger", t())]);
    let gid = host.id(g);
    host.add_conn(panel, OutputConnection::new("OnTrigger", "both", "Trigger").with_parameter("a").with_target_id(&gid));
    host.add_conn(panel, OutputConnection::new("OnStartTouch", "both", "Trigger").with_parameter("b").with_target_id(&gid));
    host.connect(g, "OnTrigger", door, "Open", true);
    io.fire_output(&mut host, panel, "OnTrigger", None, None);
    assert!(names(&opened).is_empty());
    io.fire_output(&mut host, panel, "OnStartTouch", None, None);
    assert_eq!(names(&opened), ["gate_door"]);
    // test_other_inputs_wired_into_a_gate_are_not_counted_as_signals
    let (mut io, mut host, opened) = level();
    let g = host.gate("both", "AND");
    let door = host.brush("gate_door", &[("is_door", t())]);
    let a = host.brush("a", &[("is_trigger", t())]);
    let b = host.brush("b", &[("is_trigger", t())]);
    let hk = host.brush("housekeeping", &[("is_trigger", t())]);
    let gid = host.id(g);
    host.add_conn(a, OutputConnection::new("OnTrigger", "both", "Trigger").with_parameter("a").with_target_id(&gid));
    host.add_conn(b, OutputConnection::new("OnTrigger", "both", "Trigger").with_parameter("b").with_target_id(&gid));
    host.connect(hk, "OnTrigger", g, "Reset", true);
    host.connect(g, "OnTrigger", door, "Open", true);
    io.fire_output(&mut host, a, "OnTrigger", None, None);
    io.fire_output(&mut host, b, "OnTrigger", None, None);
    assert_eq!(names(&opened), ["gate_door"]);
}

#[test]
fn a_trigger_starts_a_timer_that_drives_a_spawner() {
    let (mut io, mut host, spawned) = level();
    let trigger = host.brush("ambush", &[("is_trigger", t())]);
    let relay = host.relay("relay", &[]);
    let timer = host.timer("timer", &[("interval", Value::Float(2.0))]);
    let spawner = host.thing("logic_spawner", "spawner", &[]);
    host.connect(trigger, "OnTrigger", relay, "Trigger", true);
    host.connect(relay, "OnTrigger", timer, "Enable", true);
    host.connect(timer, "OnTimer", spawner, "Spawn", true);
    io.update_logic_timers(&mut host, &[timer], 5.0);
    assert!(names(&spawned).is_empty());
    io.fire_output(&mut host, trigger, "OnTrigger", None, None);
    io.update_logic_timers(&mut host, &[timer], 1.0);
    assert!(names(&spawned).is_empty());
    io.update_logic_timers(&mut host, &[timer], 1.5);
    assert_eq!(names(&spawned), ["spawner"]);
}

#[test]
fn a_delayed_connection_is_not_a_timer() {
    let (mut io, mut host, opened) = level();
    let plate = host.brush("plate", &[("is_trigger", t())]);
    let door = host.brush("slow_door", &[("is_door", t())]);
    let i = host.connect(plate, "OnTrigger", door, "Open", true);
    host.conn_mut(plate, i).delay = 3.0;
    io.fire_output(&mut host, plate, "OnTrigger", None, None);
    io.update(&mut host, 2.0);
    assert!(names(&opened).is_empty());
    io.update(&mut host, 1.5);
    assert_eq!(names(&opened), ["slow_door"]);
}

#[test]
fn a_world_change_survives_reloading_the_level() {
    let (mut io, mut host, _opened) = level();
    let state = host.logic_state("state", &[("store_name", s("world"))]);
    let charge = host.brush("charge", &[("is_trigger", t())]);
    host.add_conn(charge, OutputConnection::new("OnTrigger", "state", "SetValue").with_parameter("bridge_destroyed=true").with_target_id(&host.id(state)));
    io.fire_output(&mut host, charge, "OnTrigger", None, None);
    // A new level with the same registry, a new store entity of that name.
    let (mut io2, mut host2, opened2) = level();
    host2.registry = host.registry.clone();
    let new_state = host2.logic_state("state", &[("store_name", s("world"))]);
    let bridge = host2.brush("bridge", &[("is_door", t())]);
    let spawn = host2.brush("level_start", &[("is_trigger", t())]);
    host2.add_conn(spawn, OutputConnection::new("OnTrigger", "state", "Compare").with_parameter("bridge_destroyed==true").with_target_id(&host2.id(new_state)));
    host2.connect(new_state, "OnTrue", bridge, "Open", true);
    io2.fire_output(&mut host2, spawn, "OnTrigger", None, None);
    assert_eq!(names(&opened2), ["bridge"]);
}

#[test]
fn a_stored_value_reaches_another_entity_through_pass_through() {
    let (mut io, mut host, _) = level();
    let state = host.logic_state("state", &[("store_name", s("world"))]);
    host.store(state).set_value("speed", 250i64, None);
    let mover = host.brush("lift", &[("is_mover", t())]);
    let button = host.brush("button", &[("is_trigger", t())]);
    host.add_conn(button, OutputConnection::new("OnTrigger", "state", "GetValue").with_parameter("speed").with_target_id(&host.id(state)));
    host.connect(state, "OnValueRead", mover, "SetSpeed", true);
    io.fire_output(&mut host, button, "OnTrigger", None, None);
    assert_eq!(host.get(mover, "speed"), Some(&Value::Float(250.0)));
    // test_an_explicit_parameter_beats_the_pass_through_value
    let (mut io, mut host, _) = level();
    let state = host.logic_state("state", &[("store_name", s("world"))]);
    let mover = host.brush("lift", &[("is_mover", t())]);
    host.add_conn(state, OutputConnection::new("OnValueRead", "lift", "SetSpeed").with_parameter("10").with_target_id(&host.id(mover)));
    io.fire_output(&mut host, state, "OnValueRead", Some("250"), None);
    assert_eq!(host.get(mover, "speed"), Some(&Value::Float(10.0)));
}
