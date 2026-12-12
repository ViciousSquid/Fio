//! The remaining editor/io_handlers.py inputs: property-level handlers run
//! here, runtime-level ones are routed to the host (tests/io/test_glow_inputs.py,
//! the IoHost contract).

mod common;

use common::*;
use fio_json::Value;
use fio_logic::{register_all_input_handlers, EntityRef, Handler, IoManager};

fn t() -> Value {
    Value::Bool(true)
}

fn setup() -> (IoManager, MockHost) {
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    (io, MockHost::new())
}

#[test]
fn runtime_inputs_are_routed_to_the_host() {
    let (mut io, mut host) = setup();
    let door = host.brush("door", &[("is_door", t())]);
    let mover = host.brush("lift", &[("is_mover", t())]);
    let speaker = host.thing("speaker", "radio", &[]);
    let prop = host.thing("prop_physics", "crate", &[]);
    send(&mut io, &mut host, door, "Open", "");
    send(&mut io, &mut host, mover, "FollowPath", "node1");
    send(&mut io, &mut host, speaker, "PlaySound", "");
    send(&mut io, &mut host, prop, "Explode", "");
    assert_eq!(
        host.host_calls,
        vec![
            ("door".into(), "door".into(), "open".into(), "".into()),
            ("lift".into(), "mover".into(), "followpath".into(), "node1".into()),
            ("radio".into(), "speaker".into(), "playsound".into(), "".into()),
            ("crate".into(), "prop".into(), "explode".into(), "".into()),
        ]
    );
    assert!(matches!(io.handler("door", "open"), Some(Handler::Host)));
    assert!(matches!(io.handler("logic_state", "setvalue"), Some(Handler::Native(_))));
}

#[test]
fn door_and_mover_properties() {
    let (mut io, mut host) = setup();
    let door = host.brush("door", &[("is_door", t())]);
    send(&mut io, &mut host, door, "Lock", "");
    assert_eq!(host.get(door, "door_locked"), Some(&t()));
    send(&mut io, &mut host, door, "Unlock", "");
    assert_eq!(host.get(door, "door_locked"), Some(&Value::Bool(false)));
    send(&mut io, &mut host, door, "SetSpeed", "");
    assert_eq!(host.get(door, "speed"), Some(&Value::Float(128.0)));
    send(&mut io, &mut host, door, "SetSpeed", "inf");
    assert_eq!(host.get(door, "speed"), Some(&Value::Float(128.0)));
    let lift = host.brush("lift", &[("is_mover", t())]);
    send(&mut io, &mut host, lift, "SetSpeed", "-5");
    assert_eq!(host.get(lift, "speed"), Some(&Value::Float(0.0)));
    send(&mut io, &mut host, lift, "Toggle", "");
    assert_eq!(host.get(lift, "start_on"), Some(&t()));
    send(&mut io, &mut host, lift, "Stop", "");
    assert_eq!(host.get(lift, "start_on"), Some(&Value::Bool(false)));
    send(&mut io, &mut host, lift, "SetPathTarget", "floor2");
    assert_eq!(host.get(lift, "path_target"), Some(&s("floor2")));
}

#[test]
fn glow_inputs() {
    // tests/io/test_glow_inputs.py
    let (mut io, mut host) = setup();
    let b = host.brush("lamp_panel", &[("shader", s("Glow"))]);
    send(&mut io, &mut host, b, "GlowOff", "");
    assert_eq!(host.get(b, "glow_off"), Some(&t()));
    send(&mut io, &mut host, b, "ToggleGlow", "");
    assert_eq!(host.get(b, "glow_off"), None);
    send(&mut io, &mut host, b, "ToggleGlow", "");
    assert_eq!(host.get(b, "glow_off"), Some(&t()));
    send(&mut io, &mut host, b, "GlowOn", "");
    assert_eq!(host.get(b, "glow_off"), None);
    let plain = host.brush("plain", &[]);
    send(&mut io, &mut host, plain, "GlowOff", "");
    assert!(host.log.iter().any(|(_, m)| m == "Brush 'plain' has no Glow shader: the glow input shows nothing"));
}

#[test]
fn brush_visibility_and_tint() {
    let (mut io, mut host) = setup();
    let b = host.brush("wall", &[]);
    send(&mut io, &mut host, b, "Hide", "");
    assert_eq!(host.get(b, "hidden"), Some(&t()));
    assert!(host.collision_dirty >= 1);
    send(&mut io, &mut host, b, "SetTint", "10 20 x");
    assert!(host.errors().iter().any(|m| m == "SetTint: bad parameter '10 20 x' — expected 'R G B'"));
    send(&mut io, &mut host, b, "SetTint", "10 20 999 4");
    assert_eq!(host.get(b, "tint"), Some(&fio_json::parse("[10, 20, 255]").unwrap()));
    send(&mut io, &mut host, b, "ClearTint", "");
    assert_eq!(host.get(b, "tint"), None);
    send(&mut io, &mut host, b, "Toggle", "");
    assert_eq!(host.get(b, "disabled"), Some(&t()));
}

#[test]
fn monster_inputs() {
    let (mut io, mut host) = setup();
    let m = host.thing("monster", "grunt", &[("health", Value::Int(3)), ("dead", t()), ("triggered", t())]);
    host.monster_spawn_health.push((host.id(m), 50));
    send(&mut io, &mut host, m, "SetHealth", "12.9");
    assert_eq!(host.get(m, "health"), Some(&Value::Int(12)));
    send(&mut io, &mut host, m, "SetHealth", "nan");
    assert!(host.errors().iter().any(|e| e == "Monster.SetHealth: bad parameter 'nan'"));
    send(&mut io, &mut host, m, "Respawn", "");
    assert_eq!(host.get(m, "health"), Some(&Value::Int(50)));
    assert_eq!(host.get(m, "dead"), None);
    assert_eq!(host.get(m, "awake"), Some(&Value::Bool(false)));
    assert!(host.outputs_of("grunt").contains(&"OnRespawn".to_string()));
    send(&mut io, &mut host, m, "Wake", "");
    assert_eq!((host.get(m, "awake"), host.get(m, "triggered")), (Some(&t()), Some(&Value::Bool(false))));
    send(&mut io, &mut host, m, "SetTarget", "  player2 ");
    assert_eq!(host.get(m, "target_name"), Some(&s("player2")));
    send(&mut io, &mut host, m, "Kill", "");
    assert_eq!(host.get(m, "_kill"), Some(&t()));
    assert!(host.outputs_of("grunt").contains(&"OnDeath".to_string()));
    // a huge health is a Python int, kept as a big JSON integer
    send(&mut io, &mut host, m, "SetHealth", "1e20");
    assert_eq!(host.get(m, "health"), Some(&Value::BigInt("100000000000000000000".into())));
}

#[test]
fn command_spawner_and_decal_inputs() {
    let (mut io, mut host) = setup();
    let c = host.thing("logic_command", "cmd", &[("command", s(" cam 2 ")), ("disabled", Value::Bool(false))]);
    send(&mut io, &mut host, c, "Trigger", "");
    send(&mut io, &mut host, c, "RunCommand", "god");
    assert_eq!(host.console, ["cam 2", "god"]);
    assert_eq!(host.payload_of("cmd", "OnCommand").as_deref(), Some("cam 2"));
    send(&mut io, &mut host, c, "Disable", "");
    send(&mut io, &mut host, c, "RunCommand", "noclip");
    assert_eq!(host.console.len(), 2);
    let sp = host.thing("logic_spawner", "spawner", &[]);
    send(&mut io, &mut host, sp, "SetSpawnCount", "0");
    assert_eq!(host.get(sp, "spawn_count"), Some(&Value::Int(1)));
    send(&mut io, &mut host, sp, "SetMaxSpawn", " 7.9 ");
    assert_eq!(host.get(sp, "max_spawn"), Some(&Value::Int(7)));
    send(&mut io, &mut host, sp, "SetMaxSpawn", "x");
    assert_eq!(host.get(sp, "max_spawn"), Some(&Value::Int(7)));
    // int(inf) is an uncaught OverflowError in the Python: the handler fails.
    send(&mut io, &mut host, sp, "SetMaxSpawn", "inf");
    assert!(host.errors().iter().any(|e| e.starts_with("logic_spawner.SetMaxSpawn handler failed")));
    host.set_prop(sp, "_spawn_count", Value::Int(3));
    send(&mut io, &mut host, sp, "ResetCount", "");
    assert_eq!(host.get(sp, "_spawn_count"), None);
    let d = host.thing("decal", "sign", &[]);
    send(&mut io, &mut host, d, "SetText", "EXIT");
    assert_eq!(host.get(d, "text"), Some(&s("EXIT")));
    send(&mut io, &mut host, d, "ClearText", "");
    assert_eq!(host.get(d, "text"), Some(&s("")));
}

#[test]
fn timer_screen_inputs_and_path_nodes() {
    let (mut io, mut host) = setup();
    let tm = host.timer("clock", &[]);
    send(&mut io, &mut host, tm, "SetScreenText", "Time left");
    send(&mut io, &mut host, tm, "ToggleOnScreen", "");
    assert_eq!(host.get(tm, "screen_text"), Some(&s("Time left")));
    assert_eq!(host.get(tm, "show_on_screen"), Some(&t()));
    send(&mut io, &mut host, tm, "HideOnScreen", "");
    assert_eq!(host.get(tm, "show_on_screen"), Some(&Value::Bool(false)));
    send(&mut io, &mut host, tm, "Toggle", "");
    assert_eq!(host.get(tm, "timer_enabled"), Some(&t()));
    send(&mut io, &mut host, tm, "Toggle", "");
    assert_eq!(host.get(tm, "timer_enabled"), Some(&Value::Bool(false)));
    let node = host.thing("path_node", "n1", &[]);
    send(&mut io, &mut host, node, "Toggle", "");
    assert_eq!(host.get(node, "disabled"), Some(&t()));
    // Enable/Disable on a path node use the generic inputs.
    send(&mut io, &mut host, node, "Enable", "");
    assert_eq!(host.get(node, "disabled"), Some(&Value::Bool(false)));
    let _: EntityRef = node;
}

#[test]
fn trigger_flag_inputs() {
    let (mut io, mut host) = setup();
    let tr = host.brush("plate", &[("is_trigger", t())]);
    send(&mut io, &mut host, tr, "Disable", "");
    assert_eq!(host.get(tr, "disabled"), Some(&t()));
    send(&mut io, &mut host, tr, "Toggle", "");
    assert_eq!(host.get(tr, "disabled"), Some(&Value::Bool(false)));
    send(&mut io, &mut host, tr, "SetTargetNode", "spawn_b");
    assert_eq!(host.get(tr, "target_node"), Some(&s("spawn_b")));
    send(&mut io, &mut host, tr, "Teleport", "");
    assert_eq!(host.host_calls.last().unwrap().2, "teleport");
}

#[test]
fn keyvalue_queries() {
    let (io, mut host) = setup();
    let st = host.logic_state("store", &[("store_name", s("world"))]);
    assert!(io.set_keyvalue(&mut host, "store", "k", &fio_logic::StateValue::Str("5".into())));
    assert!(matches!(io.query_keyvalue(&mut host, "store", "k"), Some(fio_logic::StateValue::Int(5))));
    // a store with no entity in the scene answers from the registry
    host.registry.set("elsewhere", [("x".to_string(), fio_logic::StateValue::Bool(true))].into_iter().collect());
    assert!(matches!(io.query_keyvalue(&mut host, "elsewhere", "x"), Some(fio_logic::StateValue::Bool(true))));
    assert!(io.query_keyvalue(&mut host, "elsewhere", "y").is_none());
    assert!(!io.set_keyvalue(&mut host, "elsewhere", "y", &fio_logic::StateValue::Null));
    let _ = st;
}
