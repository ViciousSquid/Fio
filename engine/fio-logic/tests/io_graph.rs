//! Ports of tests/io/test_connections.py, test_io_reverse_index.py,
//! test_io_validation_and_dormancy.py, test_io_contract.py (the audit),
//! tests/io/test_clip_nodraw_io.py (declarations) and
//! tests/logic/test_io_group_targets.py.

mod common;

use common::*;
use fio_json::{Map, Value};
use fio_logic::connection::{self, *};
use fio_logic::groups::{visgroups_from_json, GroupScene, Visgroup};
use fio_logic::index::*;
use fio_logic::registry::IoDef;
use fio_logic::{
    entity_type_for_io, register_all_input_handlers, EntityKind, EntityRef, IoHost, IoManager,
    IoRegistry, GENERIC_INPUTS,
};

fn t() -> Value {
    Value::Bool(true)
}
fn conn(target: &str, output: &str, input: &str) -> OutputConnection {
    OutputConnection::new(output, target, input)
}

// --- test_connections.py -----------------------------------------------------------

#[test]
fn connections_are_stored_in_order_and_removed_by_equality() {
    let mut list = Vec::new();
    for o in ["A", "B", "C"] {
        add_connection(&mut list, conn("door", o, "Open"));
    }
    assert_eq!(
        list.iter()
            .map(|c| c.output_name.as_str())
            .collect::<Vec<_>>(),
        ["A", "B", "C"]
    );
    // test_removing_a_connection_leaves_the_others / ..._that_is_not_there_is_harmless
    // The revision is process-global and other tests bump it concurrently,
    // so a single equality check races. A correct no-op leaves it alone, so
    // at least one of many attempts must observe no change; an implementation
    // that bumps on a no-op fails every attempt.
    let quiet = (0..1000).any(|_| {
        let before = io_revision();
        assert!(!remove_connection(
            &mut list,
            &conn("door", "Stranger", "Open")
        ));
        io_revision() == before
    });
    assert!(quiet, "a no-op removal moved the revision");
    let before = io_revision();
    assert!(remove_connection(&mut list, &conn("door", "B", "Open")));
    assert_ne!(io_revision(), before);
    assert_eq!(list.len(), 2);
    let before = io_revision();
    clear_connections(&mut list);
    assert!(list.is_empty());
    assert_ne!(io_revision(), before);
    let before = io_revision();
    bump_io_revision();
    assert_ne!(io_revision(), before);
}

#[test]
fn entity_types_for_io() {
    let p = |pairs: &[(&str, Value)]| obj(pairs);
    let b = Some(EntityKind::Brush);
    assert_eq!(entity_type_for_io(b, Some(&p(&[])), None), "brush");
    assert_eq!(
        entity_type_for_io(b, Some(&p(&[("is_trigger", t())])), None),
        "trigger"
    );
    assert_eq!(
        entity_type_for_io(b, Some(&p(&[("is_door", t())])), None),
        "door"
    );
    assert_eq!(
        entity_type_for_io(b, Some(&p(&[("is_mover", t())])), None),
        "mover"
    );
    assert_eq!(
        entity_type_for_io(b, Some(&p(&[("is_water", t())])), None),
        "brush"
    );
    assert_eq!(
        fio_logic::manager_entity_type(b, Some(&p(&[("is_water", t())])), None),
        "water"
    );
    assert_eq!(
        entity_type_for_io(b, Some(&p(&[("is_door", t())])), Some("clip")),
        "clip"
    );
    assert_eq!(
        entity_type_for_io(
            Some(EntityKind::Thing),
            Some(&p(&[("type", s("logic_relay"))])),
            None
        ),
        "logic_relay"
    );
    assert_eq!(
        entity_type_for_io(
            Some(EntityKind::Thing),
            Some(&p(&[("type", s("prop_physics"))])),
            None
        ),
        "prop"
    );
    assert_eq!(entity_type_for_io(None, None, None), "unknown");
}

#[test]
fn connection_serialisation() {
    // test_a_connection_survives_a_dict_round_trip
    let original = OutputConnection::new("OnStartTouch", "lift", "Open")
        .with_parameter("fast")
        .with_delay(1.5)
        .with_fire_once(true)
        .with_target_id("uuid-9");
    assert_eq!(
        OutputConnection::from_dict(&original.to_dict()).unwrap(),
        original
    );
    assert_eq!(
        fio_json::dumps_compact(&Value::Object(original.to_dict())),
        r#"{"output":"OnStartTouch","target":"lift","input":"Open","parameter":"fast","delay":1.5,"fire_once":true,"target_id":"uuid-9"}"#
    );
    // test_an_empty_target_id_is_omitted_from_the_serialised_form
    assert!(!conn("door", "OnTrigger", "Open")
        .to_dict()
        .contains_key("target_id"));
    // test_a_legacy_connection_without_an_id_still_deserialises
    let legacy =
        fio_json::parse(r#"{"output": "OnTrigger", "target": "door", "input": "Open"}"#).unwrap();
    let r = OutputConnection::from_dict(legacy.as_object().unwrap()).unwrap();
    assert_eq!(
        (r.target_id.as_str(), r.delay, r.fire_once),
        ("", 0.0, false)
    );
    // delay as text is float()ed; nonsense raises
    let text = fio_json::parse(r#"{"output": "A", "delay": "2.5", "fire_once": 1}"#).unwrap();
    let r = OutputConnection::from_dict(text.as_object().unwrap()).unwrap();
    assert_eq!((r.delay, r.fire_once), (2.5, true));
    let bad = fio_json::parse(r#"{"output": "A", "delay": "soon"}"#).unwrap();
    assert!(OutputConnection::from_dict(bad.as_object().unwrap()).is_err());
    // test_serialising_an_entity_produces_one_dict_per_connection / deserialising replaces
    let list = vec![conn("d", "A", "Open"), conn("d", "B", "Open")];
    let data = serialize_connections(&list);
    assert_eq!(data.len(), 2);
    let back = deserialize_connections(&data).unwrap();
    assert_eq!(back, list);
    // test_the_fired_flag_is_not_serialised / test_reset_clears_the_fired_flag
    let mut c = conn("d", "A", "Open").with_fire_once(true);
    c.fired = true;
    assert!(!c.to_dict().contains_key("_fired"));
    let mut v = vec![c];
    reset_connections(&mut v);
    assert!(!v[0].fired);
}

// OutputConnection.from_dict copies the text fields through unconverted and
// to_dict writes them back: non-string values round-trip as they were, while
// the dispatcher sees their str() (None as "").
#[test]
fn connection_fields_round_trip_losslessly() {
    let rec = fio_json::parse(
        r#"{"output": "OnTrigger", "target": null, "input": 7, "parameter": [1, "a"], "delay": 1, "fire_once": 0, "target_id": 12}"#,
    )
    .unwrap();
    let c = OutputConnection::from_dict(rec.as_object().unwrap()).unwrap();
    assert_eq!(
        (
            c.target_name.as_str(),
            c.input_name.as_str(),
            c.parameter.as_str()
        ),
        ("", "7", "[1, 'a']")
    );
    assert_eq!(c.target_id, "12");
    assert_eq!(
        fio_json::dumps_compact(&Value::Object(c.to_dict())),
        r#"{"output":"OnTrigger","target":null,"input":7,"parameter":[1,"a"],"delay":1.0,"fire_once":false,"target_id":12}"#
    );
    // `if self.target_id:` -- a falsy non-string id is omitted.
    let rec = fio_json::parse(r#"{"output": "A", "target_id": 0}"#).unwrap();
    let c = OutputConnection::from_dict(rec.as_object().unwrap()).unwrap();
    assert!(!c.to_dict().contains_key("target_id"));
    // A null target differs from an empty one (dataclass equality).
    let a = OutputConnection::from_dict(
        fio_json::parse(r#"{"target": null}"#)
            .unwrap()
            .as_object()
            .unwrap(),
    )
    .unwrap();
    let b = OutputConnection::from_dict(
        fio_json::parse(r#"{"target": ""}"#)
            .unwrap()
            .as_object()
            .unwrap(),
    )
    .unwrap();
    assert_ne!(a, b);
    // Assigning a field supersedes the authored value.
    let mut c = a.clone();
    c.target_name = "door".into();
    assert_eq!(c.to_dict().get("target"), Some(&Value::Str("door".into())));
    // A non-object record raises.
    assert!(matches!(
        OutputConnection::from_value(&Value::Int(1)),
        Err(ConnectionError::NotAnObject(_))
    ));
    assert!(matches!(
        deserialize_connections(&[Value::Null]),
        Err(ConnectionError::NotAnObject(_))
    ));
}

// float(delay) is CPython's: Unicode digits are read, the ASCII information
// separators are not whitespace to it.
#[test]
fn connection_delay_is_python_float() {
    let delay = |text: String| {
        let mut m = Map::new();
        m.insert("delay", Value::Str(text));
        OutputConnection::from_dict(&m).map(|c| c.delay)
    };
    assert_eq!(delay("\u{661}.\u{665}".to_string()), Ok(1.5));
    assert_eq!(delay("\u{a0}2.5 ".to_string()), Ok(2.5));
    assert!(delay("\u{1c}2.5".to_string()).is_err());
}

// retarget_legacy_model_inputs tests `target_id in ids` only when the id is
// truthy *as held*: an id of 0 falls back to the name.
#[test]
fn legacy_model_retarget_uses_held_values() {
    let rec = fio_json::parse(
        r#"{"output": "A", "target": "statue", "input": "enable", "target_id": 0}"#,
    )
    .unwrap();
    let mut list = vec![OutputConnection::from_dict(rec.as_object().unwrap()).unwrap()];
    let n = connection::retarget_legacy_model_inputs_with(
        &mut list,
        |_| false,
        |v| v == &Value::Str("statue".into()),
    );
    assert_eq!(n, 1);
    assert_eq!(list[0].input_value(), Value::Str("Show".into()));
}

#[test]
fn legacy_model_inputs_are_retargeted() {
    let mut list = vec![
        conn("statue", "OnTrigger", "Enable").with_target_id("m1"),
        conn("statue", "OnTrigger", "disable"),
        conn("statue", "OnTrigger", "SetSkin"),
        conn("other", "OnTrigger", "Enable"),
    ];
    let n = connection::retarget_legacy_model_inputs(&mut list, &["m1".into()], &["statue".into()]);
    assert_eq!(n, 2);
    assert_eq!(
        list.iter()
            .map(|c| c.input_name.as_str())
            .collect::<Vec<_>>(),
        ["Show", "Hide", "SetSkin", "Enable"]
    );
}

#[test]
fn io_definitions() {
    let mut r = IoRegistry::with_defaults();
    // test_registering_io_defs_makes_them_queryable
    r.register_io(
        "test_widget",
        vec![IoDef::new("Poke", "poke it", "")],
        vec![IoDef::new("OnPoked", "it was poked", "")],
    );
    assert_eq!(r.get_input_names("test_widget"), ["Poke"]);
    assert_eq!(r.get_output_names("test_widget"), ["OnPoked"]);
    // test_io_defs_for_an_unknown_type_are_empty_not_an_error
    assert!(r.get_inputs("no_such_entity_type").is_empty());
    // test_io_def_lookup_matches_the_registered_key_exactly
    r.register_io("casetest", vec![IoDef::new("Go", "", "")], vec![]);
    assert_eq!(r.get_input_names("casetest"), ["Go"]);
    assert!(r.get_input_names("CaseTest").is_empty());
    // test_every_default_io_type_is_registered_in_lower_case
    let d = IoRegistry::with_defaults();
    assert!(d.types().all(|t| t == t.to_lowercase()));
    // registration order is the Python's
    let order: Vec<&str> = d.types().collect();
    assert_eq!(
        order,
        [
            "trigger",
            "gravity",
            "section",
            "door",
            "mover",
            "light",
            "speaker",
            "prop",
            "logic_relay",
            "logic_timer",
            "playerstart",
            "monster",
            "decal",
            "clip",
            "nodraw",
            "brush",
            "logic_gate",
            "levelchanger",
            "path_node",
            "logic_camera",
            "logic_command",
            "effect",
            "portal",
            "logic_spawner",
            "shake",
            "logic_state",
            "receptacle",
            "goal",
            "logic_dice",
            "logic_swap"
        ]
    );
    // prop_physics shares prop's I/O
    assert_eq!(d.get_input_names("prop_physics"), d.get_input_names("prop"));
    assert_eq!(d.get_inputs("logic_state").len(), 23);
    assert_eq!(d.get_outputs("logic_state").len(), 11);
    // test_the_io_lists_reset_for_triggers; test_path_node_declares_camera_arrival_output
    assert!(d.get_input_names("trigger").contains(&"Reset".to_string()));
    assert!(d
        .get_output_names("path_node")
        .contains(&"OnCameraArrived".to_string()));
    // test_clip_nodraw_io: Hide and Show only
    assert_eq!(d.get_input_names("clip"), ["Hide", "Show"]);
    assert_eq!(
        d.get_inputs("nodraw")[0].description,
        "Hide this nodraw brush: it stops being solid"
    );
    // test_is_registered_type_separates_the_two_cases
    assert!(d.is_registered_type("playerstart"));
    assert!(d.get_input_names("playerstart").is_empty());
    assert!(!d.is_registered_type("a_type_fio_has_never_heard_of"));
}

// --- test_io_contract.py: declaration vs implementation ----------------------------------

#[test]
fn every_declared_input_has_exactly_one_implementation() {
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let audit = io.audit_io_coverage();
    assert_eq!(audit.unimplemented_inputs, Vec::<(String, String)>::new());
    assert_eq!(audit.undeclared_inputs, Vec::<(String, String)>::new());
    assert_eq!(audit.unknown_types, Vec::<(String, String)>::new());
    // register_all_input_handlers registers 211 (type, input) pairs, counted
    // by hand from editor/io_handlers.py (the banner's "Registered N input
    // handlers"); and Rust's own GiveHealth, GiveAmmo, GiveItem,
    // TakeItem and CheckItem, a section's three, a portal's six for its
    // light (RimLightOn / Off, LightThroughOn / Off, DoorOfLightOn / Off), a Prop's Reset, a
    // receptacle's three, a goal's seven, a LogicDice's eleven, a LogicSwap's
    // six and a LogicCamera's ShowView and EndView.
    assert_eq!(io.handler_count(), 211 + 5 + 3 + 6 + 1 + 3 + 7 + 11 + 6 + 2);
}

#[test]
fn every_declared_input_is_demonstrable() {
    // _probe_all_inputs: call every declared input on an instance of its
    // type through the real dispatcher; none may fail, and none may fall
    // through to the generic dispatcher unless it is a generic input.
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let registry = IoRegistry::with_defaults();
    let types: Vec<String> = registry.types().map(str::to_string).collect();
    for ty in types {
        let mut host = MockHost::new();
        let e = match ty.as_str() {
            "trigger" | "door" | "mover" | "gravity" | "section" => {
                let flag = match ty.as_str() {
                    "trigger" => "is_trigger",
                    "door" => "is_door",
                    "mover" => "is_mover",
                    "section" => "is_section",
                    _ => "is_gravity_volume",
                };
                host.brush("probe", &[(flag, t())])
            }
            "brush" => host.brush("probe", &[]),
            "clip" | "nodraw" => {
                let e = host.brush("probe", &[]);
                host.ents[e.0 as usize].solid_tool =
                    Some(if ty == "clip" { "clip" } else { "nodraw" });
                e
            }
            "logic_state" => host.logic_state("probe", &[]),
            other => host.thing(other, "probe", &[]),
        };
        for def in registry.get_inputs(&ty) {
            let param = match (ty.as_str(), def.name.to_lowercase().as_str()) {
                ("logic_state", "setvalue") | ("logic_state", "setobjectvalue") => "k=1",
                ("logic_state", "clamp") => "k,0,10",
                ("logic_state", "compare") | ("logic_state", "testvalue") => "k>=1",
                ("logic_state", "copyvalue") => "k,k2",
                ("logic_state", _) => "k,1",
                (_, "settint") | (_, "setcolor") => "255 128 0",
                _ => match def.param_type.as_str() {
                    "float" => "1.0",
                    "int" => "1",
                    "bool" => "true",
                    "color" => "255 128 0",
                    "string" => "probe",
                    _ => "",
                },
            };
            let lower = def.name.to_lowercase();
            let has_handler = io.handler(&ty, &lower).is_some();
            assert!(
                has_handler || GENERIC_INPUTS.contains(&lower.as_str()),
                "{}.{} reaches nothing",
                ty,
                def.name
            );
            host.log.clear();
            send(&mut io, &mut host, e, &def.name, param);
            let failed: Vec<String> = host
                .errors()
                .into_iter()
                .filter(|m| m.contains("handler failed"))
                .collect();
            assert!(failed.is_empty(), "{}.{}: {:?}", ty, def.name, failed);
        }
    }
}

// --- test_io_reverse_index.py --------------------------------------------------------------

fn reverse_scene() -> MockHost {
    let mut h = MockHost::new();
    let button = h.brush("button", &[]);
    h.set_prop(button, "id", s("B1"));
    let door = h.brush("door", &[]);
    h.set_prop(door, "id", s("D1"));
    h.add_conn(
        button,
        OutputConnection::new("OnPressed", "door", "Open").with_target_id("D1"),
    );
    h
}

fn sources(h: &MockHost, name: &str, id: &str) -> Vec<(String, String)> {
    h.target_index()
        .find_targeting_sources(name, id, |e| h.name(e))
}

#[test]
fn reverse_index_reads_names_live() {
    let mut h = reverse_scene();
    assert_eq!(
        sources(&h, "door", "D1"),
        vec![("button".into(), "I/O: OnPressed".into())]
    );
    // test_a_source_rename_shows_up_immediately (names are read live)
    let idx = h.target_index();
    h.set_prop(EntityRef(0), "name", s("big_red_button"));
    assert_eq!(
        idx.find_targeting_sources("door", "D1", |e| h.name(e)),
        vec![("big_red_button".into(), "I/O: OnPressed".into())]
    );
    // test_a_target_rename_keeps_an_identity_addressed_connection
    assert_eq!(sources(&h, "vault_door", "D1").len(), 1);
    // test_a_connection_addressed_by_both_id_and_name_is_reported_once
    assert_eq!(sources(&h, "door", "D1").len(), 1);
    // test_deleting_the_source_removes_it_from_the_answer
    h.remove(EntityRef(0));
    assert!(sources(&h, "door", "D1").is_empty());
}

#[test]
fn reverse_index_duplicates_legacy_and_things() {
    let mut h = reverse_scene();
    let copy = h.brush("button_copy", &[]);
    h.set_prop(copy, "id", s("B2"));
    h.add_conn(
        copy,
        OutputConnection::new("OnPressed", "door", "Open").with_target_id("D1"),
    );
    let mut found = sources(&h, "door", "D1");
    found.sort();
    assert_eq!(
        found,
        vec![
            ("button".into(), "I/O: OnPressed".into()),
            ("button_copy".into(), "I/O: OnPressed".into())
        ]
    );
    // test_a_thing_source_is_reported_by_its_live_name
    let trig = h.thing("trigger", "trigger", &[]);
    h.add_conn(
        trig,
        OutputConnection::new("OnTrigger", "door", "Open").with_target_id("D1"),
    );
    assert!(sources(&h, "door", "D1").contains(&("trigger".into(), "I/O: OnTrigger".into())));
    // test_the_legacy_target_property_is_still_indexed
    let mut h = MockHost::new();
    let old = h.brush("old_trigger", &[("is_trigger", t()), ("target", s("door"))]);
    h.brush("door", &[]);
    assert_eq!(
        sources(&h, "door", ""),
        vec![("old_trigger".into(), "trigger".into())]
    );
    h.set_prop(old, "name", s("renamed_trigger"));
    assert_eq!(
        sources(&h, "door", ""),
        vec![("renamed_trigger".into(), "trigger".into())]
    );
}

#[test]
fn the_index_cache_follows_the_revision() {
    let h = reverse_scene();
    let (b, t_) = h.scene_lists();
    let mut cache = TargetIndexCache::default();
    let first = cache.get(&b, &t_, 0).get("D1").len();
    assert_eq!(first, 1);
    bump_io_revision();
    assert_eq!(cache.get(&b, &t_, 0).get("D1").len(), 1);
    // counts of incoming connections by input
    let mut h = reverse_scene();
    h.add_conn(
        EntityRef(0),
        OutputConnection::new("OnReleased", "door", "Close").with_target_id("D1"),
    );
    let idx = h.target_index();
    assert_eq!(idx.count_incoming_connections("door", "D1", ""), 2);
    assert_eq!(idx.count_incoming_connections("door", "D1", "open"), 1);
    let (b, t_) = h.scene_lists();
    let names = linked_entity_names(&idx, &b, &t_);
    assert_eq!(names.into_iter().collect::<Vec<_>>(), ["button", "door"]);
}

#[test]
fn entity_links_resolve_both_ways() {
    let mut h = reverse_scene();
    let lamp = h.thing("light", "lamp", &[]);
    h.add_conn(
        EntityRef(1),
        OutputConnection::new("OnOpen", "lamp", "TurnOn"),
    );
    let idx = h.target_index();
    let (b, _) = h.scene_lists();
    let door = b[1];
    let links = resolve_entity_links(
        &door,
        &idx,
        |id| h.find_by_id(id),
        |n| h.find_by_name(n),
        |n, g| h.find_group(n, g),
        |src, i| {
            h.connections(src)
                .get(i)
                .map(|c| (c.output_name.clone(), c.input_name.clone()))
        },
    );
    assert_eq!(links.len(), 2);
    assert_eq!(
        (links[0].target, links[0].input_name.as_str()),
        (lamp, "TurnOn")
    );
    assert_eq!(
        (links[1].source, links[1].output_name.as_str()),
        (EntityRef(0), "OnPressed")
    );
}

// --- test_io_validation_and_dormancy.py: validation ------------------------------------------------

fn codes(h: &MockHost) -> Vec<&'static str> {
    let reg = IoRegistry::with_defaults();
    let (b, t_) = h.scene_lists();
    let mut c: Vec<&'static str> = validate_scene_connections(&reg, &b, &t_, None, &no_own_io)
        .into_iter()
        .map(|p| p.code)
        .collect();
    c.sort();
    c
}

#[test]
fn validation() {
    // test_a_sound_connection_reports_nothing
    let mut h = MockHost::new();
    let button = h.brush("button", &[("is_trigger", t())]);
    let door = h.brush("door", &[("is_door", t())]);
    h.connect(button, "OnTrigger", door, "Open", true);
    assert!(codes(&h).is_empty());
    // test_a_name_addressed_connection_is_not_reported_as_broken
    h.connect(button, "OnTrigger", door, "Open", false);
    assert!(codes(&h).is_empty());
    // test_input_names_are_matched_without_regard_to_case
    h.add_conn(button, OutputConnection::new("ontrigger", "door", "OPEN"));
    assert!(codes(&h).is_empty());
    // test_generic_inputs_are_accepted_on_any_entity
    for g in GENERIC_INPUTS {
        h.add_conn(button, OutputConnection::new("OnTrigger", "door", g));
    }
    assert!(codes(&h).is_empty());
    // test_a_connection_to_a_missing_entity_is_reported
    h.add_conn(
        button,
        OutputConnection::new("OnTrigger", "ghost", "Open").with_target_id("id-ghost"),
    );
    assert_eq!(codes(&h), [PROBLEM_MISSING_TARGET]);
    // test_an_input_the_target_does_not_accept_is_reported
    let mut h = MockHost::new();
    let button = h.brush("button", &[("is_trigger", t())]);
    let door = h.brush("door", &[("is_door", t())]);
    h.connect(button, "OnTrigger", door, "Opne", true);
    assert_eq!(codes(&h), [PROBLEM_UNKNOWN_INPUT]);
    let reg = IoRegistry::with_defaults();
    let (b, t_) = h.scene_lists();
    let report = validate_scene_connections(&reg, &b, &t_, None, &no_own_io);
    assert_eq!(
        report[0].message,
        "calls 'Opne', which door entities do not accept"
    );
    // test_an_output_the_source_does_not_have_is_reported
    let mut h = MockHost::new();
    let button = h.brush("button", &[("is_trigger", t())]);
    let door = h.brush("door", &[("is_door", t())]);
    h.connect(button, "OnPushed", door, "Open", true);
    assert_eq!(codes(&h), [PROBLEM_UNKNOWN_OUTPUT]);
}

#[test]
fn validation_registered_versus_unknown_types() {
    // test_a_registered_type_with_no_inputs_still_rejects_one
    let mut h = MockHost::new();
    let start = h.thing("playerstart", "start", &[]);
    let button = h.brush("button", &[("is_trigger", t())]);
    h.connect(button, "OnTrigger", start, "Fire", true);
    assert_eq!(codes(&h), [PROBLEM_UNKNOWN_INPUT]);
    // test_a_registered_type_with_no_outputs_still_rejects_one
    let mut h = MockHost::new();
    let wall = h.brush("wall", &[]);
    let door = h.brush("door", &[("is_door", t())]);
    h.connect(wall, "OnPushed", door, "Open", true);
    assert_eq!(codes(&h), [PROBLEM_UNKNOWN_OUTPUT]);
    // test_an_unregistered_type_is_not_judged_at_all
    let mut h = MockHost::new();
    let w = h.thing("vendor_widget", "widget", &[]);
    let button = h.brush("button", &[("is_trigger", t())]);
    h.connect(button, "OnTrigger", w, "DoSomethingVendorSpecific", true);
    assert!(codes(&h).is_empty());
    // test_a_plugin_type_that_did_register_its_io_is_judged
    let mut reg = IoRegistry::with_defaults();
    reg.register_io(
        "vendor_gizmo",
        vec![IoDef::new("Spin", "Spin it", "")],
        vec![IoDef::new("OnSpun", "Spun", "")],
    );
    let mut h = MockHost::new();
    let g = h.thing("vendor_gizmo", "gizmo", &[]);
    let button = h.brush("button", &[("is_trigger", t())]);
    h.connect(button, "OnTrigger", g, "Wobble", true);
    let (b, t_) = h.scene_lists();
    let c: Vec<_> = validate_scene_connections(&reg, &b, &t_, None, &no_own_io)
        .into_iter()
        .map(|p| p.code)
        .collect();
    assert_eq!(c, [PROBLEM_UNKNOWN_INPUT]);
    // a clip brush accepts Hide and Show only, not the generic inputs
    let mut h = MockHost::new();
    let clip = h.brush("clip", &[]);
    h.ents[clip.0 as usize].solid_tool = Some("clip");
    let button = h.brush("button", &[("is_trigger", t())]);
    h.connect(button, "OnTrigger", clip, "Disable", true);
    h.connect(button, "OnTrigger", clip, "Hide", true);
    assert_eq!(codes(&h), [PROBLEM_UNKNOWN_INPUT]);
}

#[test]
fn pathnode_graph_validation() {
    let mut h = MockHost::new();
    h.thing("path_node", "a", &[("next_node", s("b"))]);
    h.thing("path_node", "b", &[("next_node", s("ghost"))]);
    h.thing("path_node", "c", &[("next_node", s("lamp"))]);
    h.thing("path_node", "d", &[("next_node", s(""))]);
    h.thing("light", "lamp", &[]);
    let reg = IoRegistry::with_defaults();
    let (b, t_) = h.scene_lists();
    let r = validate_all_scene_connections(&reg, &b, &t_, None, &no_own_io);
    assert_eq!(r.pathnode_count, 3);
    let codes: Vec<&str> = r.pathnode_problems.iter().map(|p| p.code).collect();
    assert_eq!(
        codes,
        ["missing_pathnode_target", "invalid_pathnode_target"]
    );
    assert_eq!(
        r.pathnode_problems[0].message,
        "PathNode 'b' points to missing PathNode 'ghost'."
    );
}

// --- test_io_validation_and_dormancy.py: dormancy -------------------------------------------------

/// The streaming parks an entity without a word in its record, so what an
/// input writes meanwhile is there when it wakes up.
#[test]
fn dormant_entities_keep_their_changes() {
    // test_a_delayed_event_still_reaches_an_entity_parked_in_the_meantime / test_the_change_survives_the_entity_waking_up
    let mut io = IoManager::new();
    let mut h = MockHost::new();
    let button = h.brush("button", &[("is_trigger", t())]);
    let light = h.brush("light", &[("disabled", t())]);
    let i = h.connect(button, "OnTrigger", light, "Enable", true);
    h.conn_mut(button, i).delay = 2.0;
    io.fire_output(&mut h, button, "OnTrigger", None, None);
    h.parked.push(light);
    io.update(&mut h, 3.0);
    assert!(!fio_logic::authored_flag(h.props(light), "disabled", false));
    // hide / show / toggle on a parked entity
    for (input, start_hidden, expect) in [
        ("Hide", false, true),
        ("Show", true, false),
        ("ToggleVisibility", true, false),
    ] {
        let mut io = IoManager::new();
        let mut h = MockHost::new();
        let button = h.brush("button", &[("is_trigger", t())]);
        let prop = h.brush("statue", &[("hidden", Value::Bool(start_hidden))]);
        h.connect(button, "OnTrigger", prop, input, true);
        h.parked.push(prop);
        io.fire_output(&mut h, button, "OnTrigger", None, None);
        assert_eq!(h.get(prop, "hidden"), Some(&Value::Bool(expect)), "{input}");
    }
    // test_an_entity_that_was_never_parked_behaves_exactly_as_before
    let mut io = IoManager::new();
    let mut h = MockHost::new();
    let button = h.brush("button", &[("is_trigger", t())]);
    let light = h.brush("light", &[("disabled", t())]);
    h.connect(button, "OnTrigger", light, "Enable", true);
    io.fire_output(&mut h, button, "OnTrigger", None, None);
    assert_eq!(h.get(light, "disabled"), Some(&Value::Bool(false)));
}

#[test]
fn idle_managers_do_no_work() {
    let mut io = IoManager::new();
    let mut h = MockHost::new();
    let prop = h.brush("statue", &[]);
    h.parked.push(prop);
    let before = h.props_of(prop).clone();
    for _ in 0..100 {
        io.update(&mut h, 0.1);
    }
    assert_eq!(h.props_of(prop), &before);
    for _ in 0..1000 {
        io.update(&mut h, 0.016);
    }
    assert!(io.pending_events().is_empty());
}

#[test]
fn the_activator_is_carried_through_a_chain() {
    let mut io = IoManager::new();
    let mut h = MockHost::new();
    let seen: std::sync::Arc<std::sync::Mutex<(String, String)>> = Default::default();
    let s2 = seen.clone();
    io.register_custom("brush", "record", move |io, _h, _e, _p| {
        *s2.lock().unwrap() = (
            io.current_source_id().to_string(),
            io.current_activator_id().to_string(),
        );
        Ok(())
    });
    io.register_custom("brush", "pass", |io, h, e, _p| {
        io.fire_output(h, e, "OnPass", None, None);
        Ok(())
    });
    let plate = h.brush("plate", &[("is_trigger", t())]);
    let relay = h.brush("relay", &[]);
    let sink = h.brush("sink", &[]);
    h.connect(plate, "OnTrigger", relay, "Pass", true);
    h.connect(relay, "OnPass", sink, "Record", true);
    io.fire_output(&mut h, plate, "OnTrigger", None, None);
    assert_eq!(*seen.lock().unwrap(), (h.id(relay), h.id(plate)));
    // test_outside_a_chain_there_is_no_source / test_the_source_is_unwound_after_dispatch
    assert_eq!(io.current_source_id(), "");
    assert_eq!(io.current_activator_id(), "");
    assert_eq!(io.current_source(), None);
    assert_eq!(io.current_activator(), None);
}

#[test]
fn show_wakes_only_on_a_hidden_to_visible_transition() {
    // test_generic_show_requests_a_wake_only_on_hidden_to_visible_transition
    let mut io = IoManager::new();
    let mut h = MockHost::new();
    let body = h.thing("thing", "body", &[("hidden", t())]);
    let ordinary = h.thing("thing", "ordinary", &[("hidden", Value::Bool(false))]);
    io.try_generic_input(&mut h, body, "show", "");
    io.try_generic_input(&mut h, body, "show", "");
    io.try_generic_input(&mut h, ordinary, "show", "");
    assert_eq!(h.get(body, "hidden"), Some(&Value::Bool(false)));
    assert_eq!(h.wakes, vec![body]);
    // test_generic_toggle_visibility_wakes_only_when_it_reveals
    let mut h = MockHost::new();
    let revealed = h.thing("thing", "r", &[("hidden", t())]);
    let visible = h.thing("thing", "v", &[("hidden", Value::Bool(false))]);
    io.try_generic_input(&mut h, revealed, "ToggleVisibility", "");
    io.try_generic_input(&mut h, visible, "ToggleVisibility", "");
    assert_eq!(h.get(revealed, "hidden"), Some(&Value::Bool(false)));
    assert_eq!(h.get(visible, "hidden"), Some(&Value::Bool(true)));
    assert_eq!(h.wakes, vec![revealed]);
    // test_thing_toggle_visibility_wakes_only_when_it_reveals (the prop handler)
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let mut h = MockHost::new();
    let revealed = h.thing("prop", "r", &[("hidden", t())]);
    let visible = h.thing("prop", "v", &[("hidden", Value::Bool(false))]);
    send(&mut io, &mut h, revealed, "togglevisibility", "");
    send(&mut io, &mut h, visible, "togglevisibility", "");
    assert_eq!(h.wakes, vec![revealed]);
}

// --- test_io_group_targets.py ----------------------------------------------------------------------

struct Scene {
    io: IoManager,
    h: MockHost,
    button: EntityRef,
    lamps: Vec<EntityRef>,
    speaker: EntityRef,
    outside: EntityRef,
}

fn group_scene() -> Scene {
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let mut h = MockHost::new();
    let button = h.brush("button", &[("is_trigger", t())]);
    let lamps: Vec<EntityRef> = (0..3)
        .map(|i| h.thing("light", &format!("lamp{i}"), &[("state", s("on"))]))
        .collect();
    let speaker = h.thing("speaker", "radio", &[]);
    let outside = h.thing("light", "porch", &[("state", s("on"))]);
    let mut ids: Vec<String> = lamps.iter().map(|l| h.id(*l)).collect();
    ids.push(h.id(speaker));
    h.visgroups.push(Visgroup {
        id: "hall-uuid".into(),
        name: "hall lights".into(),
        ids,
    });
    Scene {
        io,
        h,
        button,
        lamps,
        speaker,
        outside,
    }
}

impl Scene {
    fn wire(&mut self, target: &str, input: &str, target_id: &str) {
        let c = OutputConnection::new("OnTrigger", target, input).with_target_id(target_id);
        self.h.add_conn(self.button, c);
    }
    fn fire(&mut self) {
        self.io
            .fire_output(&mut self.h, self.button, "OnTrigger", None, None);
    }
    fn states(&self, es: &[EntityRef]) -> Vec<String> {
        es.iter()
            .map(|e| {
                self.h
                    .get(*e, "state")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            })
            .collect()
    }
}

#[test]
fn groups_receive_their_inputs() {
    // test_the_group_uuid_is_the_target_and_survives_a_rename
    let mut sc = group_scene();
    sc.wire("hall lights", "TurnOff", "hall-uuid");
    sc.h.visgroups[0].name = "corridor".into();
    sc.fire();
    assert_eq!(sc.states(&sc.lamps), ["off", "off", "off"]);
    // test_the_uuid_tells_apart_two_groups_with_one_name
    let mut sc = group_scene();
    let porch_id = sc.h.id(sc.outside);
    sc.h.visgroups.push(Visgroup {
        id: "other-uuid".into(),
        name: "hall lights".into(),
        ids: vec![porch_id.clone()],
    });
    sc.wire("hall lights", "TurnOff", "other-uuid");
    sc.fire();
    assert_eq!(sc.states(&[sc.outside]), ["off"]);
    assert_eq!(sc.states(&sc.lamps), ["on", "on", "on"]);
    // test_an_entity_uuid_still_wins
    let mut sc = group_scene();
    let porch_id = sc.h.id(sc.outside);
    sc.wire("hall lights", "TurnOff", &porch_id);
    sc.fire();
    assert_eq!(sc.states(&[sc.outside]), ["off"]);
    assert_eq!(sc.states(&sc.lamps), ["on", "on", "on"]);
    // test_turn_off_reaches_every_light_in_the_group / test_a_member_without_the_input_ignores_it
    let mut sc = group_scene();
    let before = sc.h.props_of(sc.speaker).clone();
    sc.wire("hall lights", "TurnOff", "");
    sc.fire();
    assert_eq!(sc.states(&sc.lamps), ["off", "off", "off"]);
    assert_eq!(sc.states(&[sc.outside]), ["on"]);
    assert_eq!(sc.h.props_of(sc.speaker), &before);
}

#[test]
fn toggle_generic_delayed_and_per_member_outputs() {
    // test_toggle_and_generic_inputs_reach_the_group
    let mut sc = group_scene();
    sc.wire("hall lights", "Toggle", "");
    sc.fire();
    assert_eq!(sc.states(&sc.lamps), ["off", "off", "off"]);
    sc.h.ents[sc.button.0 as usize].conns.clear();
    sc.wire("hall lights", "Hide", "");
    sc.fire();
    let mut all = sc.lamps.clone();
    all.push(sc.speaker);
    assert!(all.iter().all(|e| sc.h.get(*e, "hidden") == Some(&t())));
    // test_a_delayed_signal_reaches_the_group_when_it_fires
    let mut sc = group_scene();
    let c = OutputConnection::new("OnTrigger", "hall lights", "TurnOff").with_delay(0.5);
    sc.h.add_conn(sc.button, c);
    sc.fire();
    assert_eq!(sc.states(&sc.lamps[..1]), ["on"]);
    sc.io.update(&mut sc.h, 0.6);
    assert_eq!(sc.states(&sc.lamps), ["off", "off", "off"]);
    // test_each_member_fires_its_own_outputs
    let mut sc = group_scene();
    let counter = sc.h.thing("light", "counter", &[("state", s("on"))]);
    let calls = new_log();
    recording_handler(&mut sc.io, &calls, "light", "setbrightness");
    for &l in &sc.lamps.clone() {
        let n = sc.h.name(l);
        sc.h.add_conn(
            l,
            OutputConnection::new("OnTurnedOff", "counter", "SetBrightness").with_parameter(&n),
        );
    }
    sc.wire("hall lights", "TurnOff", "");
    sc.fire();
    let params: Vec<String> = calls.lock().unwrap().iter().map(|c| c.2.clone()).collect();
    assert_eq!(params, ["lamp0", "lamp1", "lamp2"]);
    let _ = counter;
}

#[test]
fn names_are_never_shadowed_and_brush_groups_work() {
    // test_an_entity_name_is_never_shadowed_by_a_group
    let mut sc = group_scene();
    let ids: Vec<String> = sc.lamps.iter().map(|l| sc.h.id(*l)).collect();
    sc.h.visgroups.push(Visgroup {
        id: "porch-group".into(),
        name: "porch".into(),
        ids,
    });
    sc.wire("porch", "TurnOff", "");
    sc.fire();
    assert_eq!(sc.states(&[sc.outside]), ["off"]);
    assert_eq!(sc.states(&sc.lamps), ["on", "on", "on"]);
    // test_a_brush_group_is_a_target_too
    let mut sc = group_scene();
    let walls: Vec<EntityRef> = (0..2)
        .map(|i| {
            sc.h.brush(&format!("wall{i}"), &[("brush_group", s("walls"))])
        })
        .collect();
    sc.wire("walls", "Hide", "");
    sc.fire();
    assert!(walls.iter().all(|w| sc.h.get(*w, "hidden") == Some(&t())));
    // test_an_unknown_name_is_still_reported_missing
    let mut sc = group_scene();
    sc.wire("no such group", "TurnOff", "");
    sc.fire();
    assert!(sc.h.errors().iter().any(|m| m.contains("not found")));
}

#[test]
fn group_membership_and_validation() {
    let sc = group_scene();
    let brushes: Vec<(EntityRef, &Map)> = vec![(sc.button, sc.h.props_of(sc.button))];
    let things: Vec<(EntityRef, &Map)> = sc
        .lamps
        .iter()
        .chain([sc.speaker, sc.outside].iter())
        .map(|e| (*e, sc.h.props_of(*e)))
        .collect();
    let gs = GroupScene {
        visgroups: &sc.h.visgroups,
        brushes: &brushes,
        things: &things,
    };
    // test_members_come_in_scene_order_and_names_are_listed
    let mut expected = sc.lamps.clone();
    expected.push(sc.speaker);
    assert_eq!(gs.members_by_name("hall lights"), Some(expected.clone()));
    assert_eq!(gs.members_by_name("nothing"), None);
    assert!(gs.group_names().contains(&"hall lights".to_string()));
    assert_eq!(gs.members_by_id("hall-uuid"), Some(expected));
    assert!(gs
        .groups()
        .contains(&("hall-uuid".to_string(), "hall lights".to_string())));
    assert_eq!(gs.group_id_of("hall lights"), "hall-uuid");
    assert_eq!(gs.group_name_of("hall-uuid"), "hall lights");
    // test_the_saved_visgroups_are_groups_in_the_standalone_player
    let v = visgroups_from_json(
        &fio_json::parse(
            r#"[{"id": "bank-uuid", "name": "bank", "visible": true, "ids": ["id-lamp0"]}]"#,
        )
        .unwrap(),
    );
    let gs2 = GroupScene {
        visgroups: &v,
        brushes: &brushes,
        things: &things,
    };
    assert_eq!(gs2.members_by_name("bank"), Some(vec![sc.lamps[0]]));
    assert_eq!(gs2.members_by_id("bank-uuid"), Some(vec![sc.lamps[0]]));
    // test_validation_accepts_a_group_and_judges_its_inputs
    let reg = IoRegistry::with_defaults();
    let member_types = vec![
        "light".to_string(),
        "light".into(),
        "light".into(),
        "speaker".into(),
    ];
    assert!(reg
        .group_input_names(member_types.iter().map(String::as_str))
        .contains(&"TurnOff".to_string()));
    let group = ResolvedTarget::Group {
        name: "hall lights".into(),
        member_types,
    };
    let ok = OutputConnection::new("OnTrigger", "hall lights", "TurnOff");
    assert!(validate_connection(&reg, &ok, Some("trigger"), &[], &group).is_empty());
    let bad = OutputConnection::new("OnTrigger", "hall lights", "Explode");
    let codes: Vec<_> = validate_connection(&reg, &bad, Some("trigger"), &[], &group)
        .into_iter()
        .map(|p| p.0)
        .collect();
    assert_eq!(codes, [PROBLEM_UNKNOWN_INPUT]);
    // test_scene_validation_resolves_group_targets
    let mut sc = group_scene();
    sc.wire("renamed long ago", "TurnOff", "hall-uuid");
    sc.wire("hall lights", "TurnOff", "");
    sc.wire("ghosts", "TurnOff", "");
    let (b, t_) = sc.h.scene_lists();
    let brushes: Vec<(EntityRef, &Map)> = b.iter().map(|s| (s.entity, s.props)).collect();
    let things: Vec<(EntityRef, &Map)> = t_.iter().map(|s| (s.entity, s.props)).collect();
    let gs = GroupScene {
        visgroups: &sc.h.visgroups,
        brushes: &brushes,
        things: &things,
    };
    let report = validate_scene_connections(&reg, &b, &t_, Some(&gs), &no_own_io);
    let missing: Vec<String> = report
        .iter()
        .filter(|p| p.code == PROBLEM_MISSING_TARGET)
        .map(|p| sc.h.connections(p.source)[p.connection].target_name.clone())
        .collect();
    assert_eq!(missing, ["ghosts"]);
}
