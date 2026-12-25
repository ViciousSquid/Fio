//! Ports of tests/logic/test_logic_state.py and the entity half of
//! tests/logic/test_state_value_limits.py: the LogicState entity through the
//! real I/O handlers.

mod common;

use common::*;
use fio_json::{dumps_compact, Value};
use fio_logic::store::{object_key, GlobalStore, LogicStateMut, MAX_PAIRS};
use fio_logic::values::{same_value, Num};
use fio_logic::{register_all_input_handlers, EntityRef, HostEvent, IoManager, OutputConnection, StateMap, StateValue as V};

const UUID_TEXT: &str = "550e8400-e29b-41d4-a716-446655440000";

/// `Bench()`: a store named "world" wired into a manager with every handler.
fn bench(extra: &[(&str, Value)]) -> (IoManager, MockHost, EntityRef) {
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let mut host = MockHost::new();
    let mut props = vec![("store_name", s("world"))];
    props.extend(extra.iter().cloned());
    let store = host.logic_state("Store_1", &props);
    (io, host, store)
}

fn send(io: &mut IoManager, host: &mut MockHost, e: EntityRef, input: &str, param: &str) {
    send_from(io, host, e, input, param, e);
}

fn outputs(host: &MockHost) -> Vec<String> {
    host.outputs_of("Store_1")
}

fn val(host: &mut MockHost, e: EntityRef, key: &str) -> Option<V> {
    host.store(e).get_value(key).cloned()
}

fn is(v: Option<V>, expected: V) -> bool {
    matches!(v, Some(ref x) if same_value(x, &expected))
}

// --- Create / set / get --------------------------------------------------------

#[test]
fn setvalue_stores_typed_values() {
    let (mut io, mut host, st) = bench(&[]);
    // test_setvalue_stores_a_typed_value
    send(&mut io, &mut host, st, "SetValue", "killed=3");
    assert!(is(val(&mut host, st, "killed"), V::Int(3)));
    assert_eq!(host.store(st).value_type("killed"), "int");
    // test_setvalue_with_no_value_sets_the_flag
    send(&mut io, &mut host, st, "SetValue", "door_unlocked");
    assert!(is(val(&mut host, st, "door_unlocked"), V::Int(1)));
    // test_setvalue_can_be_told_the_type
    send(&mut io, &mut host, st, "SetValue", "door_code:string=007");
    assert!(is(val(&mut host, st, "door_code"), V::Str("007".into())));
    assert_eq!(host.store(st).value_type("door_code"), "string");
    // test_a_uuid_value_keeps_its_type
    send(&mut io, &mut host, st, "SetValue", &format!("boss={UUID_TEXT}"));
    assert_eq!(host.store(st).value_type("boss"), "uuid");
    // test_a_boolean_value_keeps_its_type
    send(&mut io, &mut host, st, "SetValue", "boss_dead=true");
    assert!(is(val(&mut host, st, "boss_dead"), V::Bool(true)));
    assert_eq!(host.store(st).value_type("boss_dead"), "bool");
}

#[test]
fn refused_and_read_paths() {
    let (mut io, mut host, st) = bench(&[]);
    // test_a_value_that_does_not_fit_its_declared_type_is_refused
    send(&mut io, &mut host, st, "SetValue", "hp:int=banana");
    assert!(!host.store(st).has_key("hp"));
    assert!(outputs(&host).contains(&"OnStoreFull".to_string()));
    // test_getvalue_fires_onvalueread_with_the_value
    host.store(st).set_value("stage", 3i64, None);
    send(&mut io, &mut host, st, "GetValue", "stage");
    assert_eq!(host.payload_of("Store_1", "OnValueRead").as_deref(), Some("3"));
    // test_getvalue_on_a_missing_key_fires_onkeynotfound
    send(&mut io, &mut host, st, "GetValue", "nothing");
    assert_eq!(outputs(&host), ["OnKeyNotFound"]);
    // test_a_blank_key_is_refused
    let w = host.store(st).apply_value("  ", &V::Int(1), None);
    assert!(!w.ok && !w.changed && w.stored.is_none());
}

// --- Changed vs unchanged ---------------------------------------------------------

#[test]
fn changed_versus_unchanged() {
    let (mut io, mut host, st) = bench(&[]);
    // test_a_first_write_is_a_change
    send(&mut io, &mut host, st, "SetValue", "alarm=1");
    assert_eq!(outputs(&host), ["OnValueSet", "OnValueChanged"]);
    // test_writing_the_same_value_again_is_not_a_change
    send(&mut io, &mut host, st, "SetValue", "alarm=1");
    assert_eq!(outputs(&host), ["OnValueSet"]);
    // test_writing_a_different_value_is_a_change
    send(&mut io, &mut host, st, "SetValue", "alarm=2");
    assert_eq!(outputs(&host), ["OnValueSet", "OnValueChanged"]);
    // test_onvaluechanged_reports_the_new_value
    send(&mut io, &mut host, st, "SetValue", "stage=2");
    assert_eq!(host.payload_of("Store_1", "OnValueChanged").as_deref(), Some("stage=2"));
    // and the plugin bus hears every change
    assert!(matches!(host.events.last(), Some(HostEvent::StateChanged { store, key, .. }) if store == "world" && key == "stage"));
}

#[test]
fn the_same_number_in_a_different_type_is_a_change() {
    let (mut io, mut host, st) = bench(&[]);
    host.store(st).set_value("x", true, None);
    send(&mut io, &mut host, st, "SetValue", "x:int=1");
    assert!(outputs(&host).contains(&"OnValueChanged".to_string()));
}

// --- Clearing --------------------------------------------------------------------

#[test]
fn clearing() {
    let (mut io, mut host, st) = bench(&[]);
    host.store(st).set_value("flag", true, None);
    send(&mut io, &mut host, st, "ClearKey", "flag");
    assert!(!host.store(st).has_key("flag"));
    assert_eq!(outputs(&host), ["OnValueCleared", "OnKeyCleared"]);
    send(&mut io, &mut host, st, "ClearKey", "absent");
    assert!(outputs(&host).is_empty());
    host.store(st).set_value("a", 1i64, None);
    host.store(st).set_value("b", 2i64, None);
    send(&mut io, &mut host, st, "ClearAll", "");
    assert_eq!(host.store(st).get_pair_count(), 0);
    // test_a_key_holding_null_still_exists
    send(&mut io, &mut host, st, "SetValue", "flag=null");
    assert!(host.store(st).has_key("flag"));
    assert!(is(val(&mut host, st, "flag"), V::Null));
}

// --- Arithmetic --------------------------------------------------------------------

#[test]
fn increments_and_decrements() {
    let (mut io, mut host, st) = bench(&[]);
    send(&mut io, &mut host, st, "Increment", "killed");
    assert!(is(val(&mut host, st, "killed"), V::Int(1)));
    assert_eq!(host.payload_of("Store_1", "OnValueChanged").as_deref(), Some("killed=1"));
    let (mut io, mut host, st) = bench(&[]);
    send(&mut io, &mut host, st, "Increment", "killed,5");
    assert!(is(val(&mut host, st, "killed"), V::Int(5)));
    host.store(st).set_value("ammo", 10i64, None);
    send(&mut io, &mut host, st, "Decrement", "ammo,3");
    assert!(is(val(&mut host, st, "ammo"), V::Int(7)));
}

#[test]
fn arithmetic_inputs() {
    // test_arithmetic_inputs
    let cases: [(&str, &str, i64, V); 6] = [
        ("Add", "n,4", 3, V::Int(7)),
        ("Subtract", "n,4", 3, V::Int(-1)),
        ("Multiply", "n,4", 3, V::Int(12)),
        ("Divide", "n,2", 7, V::Float(3.5)),
        ("Min", "n,2", 7, V::Int(2)),
        ("Max", "n,2", 7, V::Int(7)),
    ];
    for (input, param, start, expected) in cases {
        let (mut io, mut host, st) = bench(&[]);
        host.store(st).set_value("n", start, None);
        send(&mut io, &mut host, st, input, param);
        assert!(is(val(&mut host, st, "n"), expected), "{input} {param}");
    }
}

#[test]
fn clamp_divide_toggle_and_legacy_counter() {
    let (mut io, mut host, st) = bench(&[]);
    host.store(st).set_value("n", 42i64, None);
    send(&mut io, &mut host, st, "Clamp", "n,0,10");
    assert!(is(val(&mut host, st, "n"), V::Int(10)));
    host.store(st).set_value("n", 7i64, None);
    send(&mut io, &mut host, st, "Divide", "n,0");
    assert!(is(val(&mut host, st, "n"), V::Int(7)));
    send(&mut io, &mut host, st, "Toggle", "flag");
    assert!(is(val(&mut host, st, "flag"), V::Bool(true)));
    send(&mut io, &mut host, st, "Toggle", "flag");
    assert!(is(val(&mut host, st, "flag"), V::Bool(false)));
    // test_arithmetic_heals_a_legacy_string_counter
    host.ents[st.0 as usize].state.as_mut().unwrap().insert("killed", V::Str("4".into()));
    send(&mut io, &mut host, st, "Increment", "killed");
    assert!(is(val(&mut host, st, "killed"), V::Int(5)));
}

/// `Random` (Rust only): every number from low to high, none outside, told of
/// as any write is; another session does not begin with the same ones.
#[test]
fn random_picks_every_number_of_its_range() {
    let (mut io, mut host, st) = bench(&[]);
    let mut met = [0; 5];
    for _ in 0..300 {
        send(&mut io, &mut host, st, "Random", "style, 1, 3");
        let Some(V::Int(n)) = val(&mut host, st, "style") else { panic!("not a whole number") };
        met[n as usize] += 1;
    }
    assert_eq!((met[0], met[4]), (0, 0));
    assert!(met[1..4].iter().all(|n| *n > 50), "{met:?}");
    assert_eq!(outputs(&host).iter().filter(|o| *o == "OnValueSet").count(), 300);
    // From 1; an end alone; the ends the wrong way round; below nought.
    for (param, low, high) in [("n,6", 1, 6), ("n,4,4", 4, 4), ("n,3,1", 1, 3), ("n,-2,-1", -2, -1)] {
        for _ in 0..40 {
            send(&mut io, &mut host, st, "Random", param);
            let Some(V::Int(n)) = val(&mut host, st, "n") else { panic!("{param}") };
            assert!((low..=high).contains(&n), "{param}: {n}");
        }
    }
    for wrong in ["", "n", ",1,3", "n,one,3", "n,1,2,3", "n,1.5"] {
        host.store(st).set_value("n", 77i64, None);
        send(&mut io, &mut host, st, "Random", wrong);
        assert!(is(val(&mut host, st, "n"), V::Int(77)), "{wrong}");
    }
    send(&mut io, &mut host, st, "Random", &format!("n,{},{}", i64::MIN, i64::MAX));

    let drawn = |seed: Option<u64>| {
        let (mut io, mut host, st) = bench(&[]);
        if let Some(seed) = seed {
            io.seed_chance(seed);
        }
        (0..8)
            .map(|_| {
                send(&mut io, &mut host, st, "Random", "n,1,1000000");
                format!("{:?}", val(&mut host, st, "n"))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(drawn(Some(7)), drawn(Some(7)));
    assert_ne!(drawn(None), drawn(None));
}

// --- Queries ----------------------------------------------------------------------

#[test]
fn compare_and_exists() {
    let (mut io, mut host, st) = bench(&[]);
    host.store(st).set_value("killed", 5i64, None);
    send(&mut io, &mut host, st, "Compare", "killed>=5");
    assert!(outputs(&host).contains(&"OnTrue".into()) && !outputs(&host).contains(&"OnFalse".into()));
    assert!(outputs(&host).contains(&"OnCompareTrue".into()));
    send(&mut io, &mut host, st, "TestValue", "killed>=5");
    assert!(outputs(&host).contains(&"OnTrue".into()));
    host.store(st).set_value("killed", 4i64, None);
    send(&mut io, &mut host, st, "Compare", "killed>=5");
    assert!(outputs(&host).contains(&"OnFalse".into()));
    send(&mut io, &mut host, st, "Compare", "absent>=5");
    assert_eq!(outputs(&host), ["OnKeyNotFound"]);
    host.store(st).set_value("killed", 7i64, None);
    send(&mut io, &mut host, st, "Compare", "killed>=5");
    assert_eq!(host.payload_of("Store_1", "OnTrue").as_deref(), Some("7"));
    host.store(st).set_value("door_unlocked", true, None);
    send(&mut io, &mut host, st, "Compare", "door_unlocked==true");
    assert!(outputs(&host).contains(&"OnTrue".into()));
    // test_exists_and_missing_are_inverses
    host.store(st).set_value("here", 1i64, None);
    send(&mut io, &mut host, st, "Exists", "here");
    assert!(outputs(&host).contains(&"OnTrue".into()));
    send(&mut io, &mut host, st, "Missing", "here");
    assert!(outputs(&host).contains(&"OnFalse".into()));
    send(&mut io, &mut host, st, "Exists", "gone");
    assert!(outputs(&host).contains(&"OnFalse".into()));
    send(&mut io, &mut host, st, "Missing", "gone");
    assert!(outputs(&host).contains(&"OnTrue".into()));
    // test_a_comparison_with_no_operator_does_nothing
    send(&mut io, &mut host, st, "Compare", "killed");
    assert!(outputs(&host).is_empty());
}

// --- Copying ------------------------------------------------------------------------

#[test]
fn copying() {
    let (mut io, mut host, st) = bench(&[]);
    host.store(st).set_value("a", 5i64, None);
    send(&mut io, &mut host, st, "CopyValue", "a,b");
    assert!(is(val(&mut host, st, "b"), V::Int(5)));
    host.registry.set("other", [("score".to_string(), V::Int(9))].into_iter().collect());
    send(&mut io, &mut host, st, "CopyValue", "other.score,score");
    assert!(is(val(&mut host, st, "score"), V::Int(9)));
    send(&mut io, &mut host, st, "CopyValue", "nope,here");
    assert!(!host.store(st).has_key("here"));
    assert!(outputs(&host).contains(&"OnKeyNotFound".into()));
    host.registry.set("other", [("a".to_string(), V::Int(1)), ("b".to_string(), V::Int(2))].into_iter().collect());
    let (mut io, mut host2, st2) = bench(&[]);
    host2.registry = host.registry.clone();
    send(&mut io, &mut host2, st2, "CopyFrom", "other");
    assert!(is(val(&mut host2, st2, "a"), V::Int(1)) && is(val(&mut host2, st2, "b"), V::Int(2)));
}

// --- Capacity ------------------------------------------------------------------------

#[test]
fn capacity() {
    // (Python: 25)
    let (_io, mut host, st) = bench(&[]);
    assert_eq!(host.store(st).capacity(), Some(MAX_PAIRS));
    assert_eq!(MAX_PAIRS, 100);
    for i in 0..101i64 {
        host.store(st).set_value(&format!("k{i}"), i, None);
    }
    assert_eq!(host.store(st).get_pair_count(), 100);
    // test_a_full_store_refuses_new_keys_and_says_so
    let (mut io, mut host, st) = bench(&[]);
    host.set_prop(st, "capacity", Value::Int(2));
    send(&mut io, &mut host, st, "SetValue", "a=1");
    send(&mut io, &mut host, st, "SetValue", "b=2");
    send(&mut io, &mut host, st, "SetValue", "c=3");
    assert_eq!(outputs(&host), ["OnStoreFull"]);
    assert!(!host.store(st).has_key("c"));
    // test_a_full_store_still_updates_a_key_it_already_has
    let (mut io, mut host, st) = bench(&[]);
    host.set_prop(st, "capacity", Value::Int(1));
    send(&mut io, &mut host, st, "SetValue", "a=1");
    send(&mut io, &mut host, st, "SetValue", "a=2");
    assert!(is(val(&mut host, st, "a"), V::Int(2)));
    // test_capacity_can_be_raised
    let (_io, mut host, st) = bench(&[]);
    host.set_prop(st, "capacity", Value::Int(200));
    for i in 0..140i64 {
        host.store(st).set_value(&format!("k{i}"), i, None);
    }
    assert_eq!(host.store(st).get_pair_count(), 140);
    // Python's int() on the property: text, floats and nonsense.
    host.set_prop(st, "capacity", s(" 3 "));
    assert_eq!(host.store(st).capacity(), Some(3));
    host.set_prop(st, "capacity", Value::Float(2.9));
    assert_eq!(host.store(st).capacity(), Some(2));
    host.set_prop(st, "capacity", Value::Int(-4));
    assert_eq!(host.store(st).capacity(), Some(1));
    host.set_prop(st, "capacity", s("lots"));
    assert_eq!(host.store(st).capacity(), Some(MAX_PAIRS));
    // int(inf) raises OverflowError, which `capacity` does not catch: the
    // handler fails and fires nothing; an existing key is still writable.
    let (mut io, mut host, st) = bench(&[]);
    host.set_prop(st, "capacity", Value::Float(f64::INFINITY));
    send(&mut io, &mut host, st, "SetValue", "a=1");
    assert!(outputs(&host).is_empty());
    assert!(!host.store(st).has_key("a"));
    assert!(host.errors().iter().any(|m| m.starts_with("logic_state.SetValue handler failed")));
}

// --- Object-local state ---------------------------------------------------------------

#[test]
fn object_local_state() {
    let (mut io, mut host, st) = bench(&[("capacity", Value::Int(50))]);
    let a = host.thing("monster", "a", &[]);
    let b = host.thing("monster", "b", &[]);
    send_from(&mut io, &mut host, st, "SetObjectValue", "looted=true", a);
    send_from(&mut io, &mut host, st, "SetObjectValue", "looted=false", b);
    let (ida, idb) = (host.id(a), host.id(b));
    assert!(matches!(host.store(st).get_object_value(&ida, "looted"), Some(V::Bool(true))));
    assert!(matches!(host.store(st).get_object_value(&idb, "looted"), Some(V::Bool(false))));
    // test_object_local_state_lives_in_the_same_store
    let key = object_key(&ida, "looted");
    assert!(host.store(st).get_all_pairs().contains_key(&key));
    assert!(matches!(host.registry.get("world").unwrap().get(&key), Some(V::Bool(true))));
    // test_clearing_one_objects_state_leaves_the_others
    host.store(st).set_value("world_flag", 1i64, None);
    assert_eq!(host.store(st).clear_object_state(&ida), 1);
    assert!(matches!(host.store(st).get_object_value(&idb, "looted"), Some(V::Bool(false))));
    assert!(is(val(&mut host, st, "world_flag"), V::Int(1)));
}

#[test]
fn object_local_state_follows_the_activator_through_a_relay() {
    let (mut io, mut host, st) = bench(&[]);
    let monster = host.thing("monster", "mon", &[]);
    let relay = host.relay("relay", &[]);
    host.connect(monster, "OnDeath", relay, "Trigger", true);
    let c = OutputConnection::new("OnTrigger", "Store_1", "SetObjectValue")
        .with_parameter("looted=true")
        .with_target_id(&host.id(st));
    host.add_conn(relay, c);
    io.fire_output(&mut host, monster, "OnDeath", None, None);
    let id = host.id(monster);
    assert!(matches!(host.store(st).get_object_value(&id, "looted"), Some(V::Bool(true))));
}

// --- Persistence -------------------------------------------------------------------------

#[test]
fn persistence_through_the_registry() {
    let (mut io, mut host, st) = bench(&[]);
    send(&mut io, &mut host, st, "SetValue", "stage=2");
    assert!(matches!(host.registry.get("world").unwrap().get("stage"), Some(V::Int(2))));
    // test_two_stores_sharing_a_name_share_their_values
    let mut h = MockHost::new();
    let first = h.logic_state("first", &[("store_name", s("world"))]);
    h.store(first).set_value("bridge_destroyed", true, None);
    let second = h.logic_state("second", &[("store_name", s("world"))]);
    assert!(is(val(&mut h, second, "bridge_destroyed"), V::Bool(true)));
    // test_named_stores_do_not_leak_into_each_other
    let a = h.logic_state("sa", &[("store_name", s("a"))]);
    h.store(a).set_value("x", 1i64, None);
    let b = h.logic_state("sb", &[("store_name", s("b"))]);
    assert!(!h.store(b).has_key("x"));
    // test_initial_data_seeds_a_store_that_does_not_exist_yet
    let init = fio_json::parse(r#"{"stage": 1}"#).unwrap();
    let f = h.logic_state("fresh", &[("store_name", s("fresh")), ("initial_data", init.clone())]);
    assert!(is(val(&mut h, f, "stage"), V::Int(1)));
    // test_a_persisted_store_wins_over_initial_data
    h.registry.set("seeded", [("stage".to_string(), V::Int(7))].into_iter().collect());
    let sd = h.logic_state("seeded", &[("store_name", s("seeded")), ("initial_data", init)]);
    assert!(is(val(&mut h, sd, "stage"), V::Int(7)));
    // the default store name is the entity name
    let named = h.logic_state("Named_7", &[]);
    assert_eq!(h.store(named).store_name(), "Named_7");
}

#[test]
fn a_store_round_trips_through_a_map_file() {
    let mut h = MockHost::new();
    let st = h.logic_state("Store_1", &[("store_name", s("world"))]);
    for key in ["zeta", "alpha", "mid"] {
        h.store(st).set_value(key, 1i64, None);
    }
    h.store(st).set_value("stage", 3i64, None);
    h.store(st).set_value("flag", true, None);
    let runtime = h.store(st).to_runtime_data();
    // test_saving_a_store_is_deterministic
    assert_eq!(runtime.keys().cloned().collect::<Vec<_>>(), ["alpha", "flag", "mid", "stage", "zeta"]);
    assert_eq!(dumps_compact(&Value::Object(runtime.clone())), dumps_compact(&Value::Object(h.store(st).to_runtime_data())));
    // restore into a fresh registry
    let mut record = fio_json::Map::new();
    record.insert("runtime_data", Value::Object(runtime));
    let mut h2 = MockHost::new();
    let r = h2.logic_state("Store_1", &[("store_name", s("world"))]);
    h2.store(r).restore_from_record(&record);
    assert!(is(val(&mut h2, r, "stage"), V::Int(3)));
    assert!(is(val(&mut h2, r, "flag"), V::Bool(true)));
    assert!(h2.registry.get("world").is_some());
}

#[test]
fn string_values_load_untouched_and_still_work() {
    let mut h = MockHost::new();
    let st = h.logic_state("Store_1", &[("store_name", s("world"))]);
    let record = fio_json::parse(r#"{"runtime_data": {"killed": "4", "flag": "true"}}"#).unwrap();
    h.store(st).restore_from_record(record.as_object().unwrap());
    assert!(is(val(&mut h, st, "killed"), V::Str("4".into())));
    assert_eq!(h.store(st).compare("killed", ">=", &V::Int(4)), (true, true));
    assert_eq!(h.store(st).compare("flag", "==", &V::Str("true".into())), (true, true));
}

#[test]
fn reset_stores_puts_back_initial_data() {
    let mut h = MockHost::new();
    let init = fio_json::parse(r#"{"stage": 1}"#).unwrap();
    let st = h.logic_state("Store_1", &[("store_name", s("world")), ("initial_data", init)]);
    h.store(st).set_value("stage", 9i64, None);
    h.registry.set("other", StateMap::new());
    let ent = &mut h.ents[st.0 as usize];
    fio_logic::store::reset_stores(&mut h.registry, [(&ent.props, ent.state.as_mut().unwrap())]);
    assert!(h.registry.get("other").is_none());
    assert!(is(val(&mut h, st, "stage"), V::Int(1)));
    assert!(matches!(h.registry.get("world").unwrap().get("stage"), Some(V::Int(1))));
}

// --- Plugin registry compatibility ----------------------------------------------------------

#[test]
fn plugins_share_the_registry_and_speak_strings() {
    let mut h = MockHost::new();
    let st = h.logic_state("S", &[("store_name", s("shared"))]);
    h.store(st).set_value("stage", 3i64, None);
    h.store(st).set_value("flag", true, None);
    h.store(st).set_value("count", 5i64, None);
    let g = GlobalStore { registry: &mut h.registry };
    assert_eq!(g.get("stage", "shared"), Some(Some("3".into())));
    assert_eq!(g.get("flag", "shared"), Some(Some("true".into())));
    assert_eq!(
        g.all("shared"),
        vec![("stage".into(), Some("3".into())), ("flag".into(), Some("true".into())), ("count".into(), Some("5".into()))]
    );
    assert_eq!(g.get("absent", "shared"), None);
    // test_a_plugin_write_is_visible_to_the_map
    let mut h = MockHost::new();
    GlobalStore { registry: &mut h.registry }.set("stage", "4", "shared");
    let st = h.logic_state("S2", &[("store_name", s("shared"))]);
    assert_eq!(h.store(st).compare("stage", "==", &V::Int(4)), (true, true));
}

// --- test_state_value_limits.py: the entity through the handlers -------------------------------

#[test]
fn setvalue_refuses_an_unstorable_number() {
    let nines40 = "9".repeat(40);
    let nines5000 = "9".repeat(5000);
    let params = [
        "x=1e999".to_string(),
        "x=-1e999".into(),
        "x:float=nan".into(),
        "x:float=inf".into(),
        "x:int=1e999".into(),
        format!("x={nines40}"),
        format!("x={nines5000}"),
        format!("x:int={nines40}"),
    ];
    for p in params {
        let (mut io, mut host, st) = bench(&[]);
        send(&mut io, &mut host, st, "SetValue", "x=3");
        send(&mut io, &mut host, st, "SetValue", &p);
        assert_eq!(outputs(&host), ["OnStoreFull"], "{}", &p[..p.len().min(20)]);
        assert!(is(val(&mut host, st, "x"), V::Int(3)));
        let saved = host.store(st).to_runtime_data();
        assert!(!dumps_compact(&Value::Object(saved)).contains("NaN"));
    }
}

#[test]
fn string_typed_and_object_unstorable() {
    let (mut io, mut host, st) = bench(&[]);
    send(&mut io, &mut host, st, "SetValue", "code:string=1e999");
    assert!(is(val(&mut host, st, "code"), V::Str("1e999".into())));
    assert!(outputs(&host).contains(&"OnValueSet".into()));
    // test_setobjectvalue_refuses_an_unstorable_number
    send(&mut io, &mut host, st, "SetObjectValue", "hp=1e999");
    assert_eq!(outputs(&host), ["OnStoreFull"]);
}

#[test]
fn nan_cannot_make_onvaluechanged_fire_on_every_write() {
    let (mut io, mut host, st) = bench(&[]);
    for _ in 0..3 {
        send(&mut io, &mut host, st, "SetValue", "y:float=nan");
        assert!(!outputs(&host).contains(&"OnValueChanged".into()));
    }
    let w = host.store(st).apply_value("y", &V::Float(f64::NAN), Some("float"));
    assert!(!w.ok);
    host.store(st).apply_value("y", &V::Float(f64::NAN), None);
    let w = host.store(st).apply_value("y", &V::Float(f64::NAN), None);
    assert!(!w.changed);
    assert!(matches!(w.stored, Some(V::Str(ref t)) if t == "nan"));
}

#[test]
fn multiply_in_a_loop_cannot_make_the_store_unsaveable() {
    let (mut io, mut host, st) = bench(&[]);
    send(&mut io, &mut host, st, "SetValue", "b=10");
    let mut refused = 0;
    let big = format!("b,1{}", "0".repeat(84));
    for _ in 0..80 {
        send(&mut io, &mut host, st, "Multiply", &big);
        refused += (outputs(&host) == ["OnStoreFull"]) as usize;
    }
    for _ in 0..80 {
        send(&mut io, &mut host, st, "Multiply", "b,1000000");
        refused += (outputs(&host) == ["OnStoreFull"]) as usize;
    }
    assert!(matches!(val(&mut host, st, "b"), Some(V::Int(_))));
    assert!(refused >= 150, "{refused}");
}

#[test]
fn arithmetic_inputs_refuse_and_leave_the_value_alone() {
    let n5000 = format!("n,{}", "9".repeat(5000));
    let cases = [
        ("Add", "n,1e999"),
        ("Subtract", "n,1e999"),
        ("Multiply", "n,1e999"),
        ("Increment", "n,1e999"),
        ("Decrement", "n,1e999"),
        ("Max", "n,1e999"),
        ("Min", "n,-1e999"),
        ("Add", n5000.as_str()),
        ("Divide", "n,0"),
    ];
    for (input, param) in cases {
        let (mut io, mut host, st) = bench(&[]);
        send(&mut io, &mut host, st, "SetValue", "n=5");
        send(&mut io, &mut host, st, input, param);
        assert_eq!(outputs(&host), ["OnStoreFull"], "{input}");
        assert!(is(val(&mut host, st, "n"), V::Int(5)));
    }
}

#[test]
fn ordinary_writes_and_arithmetic_are_unaffected() {
    let (mut io, mut host, st) = bench(&[]);
    send(&mut io, &mut host, st, "SetValue", &format!("n={}", i64::MAX - 1));
    send(&mut io, &mut host, st, "Increment", "n");
    assert!(is(val(&mut host, st, "n"), V::Int(i64::MAX)));
    assert_eq!(outputs(&host), ["OnValueSet", "OnValueChanged"]);
    send(&mut io, &mut host, st, "SetValue", "f=1e308");
    assert!(is(val(&mut host, st, "f"), V::Float(1e308)));
    send(&mut io, &mut host, st, "Clamp", "f,0,1e999");
    assert!(is(val(&mut host, st, "f"), V::Float(1e308)));
}

#[test]
fn a_store_holding_unsaveable_numbers_can_be_saved_again() {
    let (_io, mut host, st) = bench(&[]);
    host.ents[st.0 as usize].state.as_mut().unwrap().insert("a", V::Float(f64::NAN));
    let saved = host.store(st).to_runtime_data();
    assert_eq!(saved.get("a"), Some(&Value::Str("nan".into())));
}

#[test]
fn increment_and_decrement_methods() {
    let mut h = MockHost::new();
    let st = h.logic_state("S", &[]);
    let mut s: LogicStateMut<'_> = h.store(st);
    assert!(same_value(&s.increment("k", Num::Int(2)), &V::Int(2)));
    assert!(same_value(&s.decrement("k", &V::Str("5".into())), &V::Int(-3)));
    // decrement of a non-numeric amount subtracts one
    assert!(same_value(&s.decrement("k", &V::Str("abc".into())), &V::Int(-4)));
    // a refused increment returns the value it left alone
    assert!(same_value(&s.increment("k", Num::Float(f64::INFINITY)), &V::Int(-4)));
    assert!(same_value(&s.increment("  ", Num::Int(1)), &V::Int(0)));
}
