//! The I/O tables of every type against Python's: names, order,
//! descriptions (the tooltips), parameter types, what a group accepts and
//! which inputs have code behind them. Fixture: `tests/diff/fixtures/io_registry.json`
//! (`diff/python/emit_io_registry_fixtures.py`).

use fio_json::Value;
use fio_logic::handlers::register_all_input_handlers;
use fio_logic::registry::{io_type, is_generic_input, IoDef, IoRegistry, SOLID_TOOL_TYPES};
use fio_logic::IoManager;
use std::collections::BTreeSet;

fn fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/diff/fixtures/io_registry.json"
    );
    fio_json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().unwrap()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn defs(v: &Value) -> Vec<IoDef> {
    list(v)
        .iter()
        .map(|d| IoDef::new(text(&list(d)[0]), text(&list(d)[1]), text(&list(d)[2])))
        .collect()
}

/// What Rust alone has (PARITY.md, "Monsters and pickups", "Monsters' inventories and
/// weapons", "Light from portals"); everything else
/// is Python's to the letter.
const RUST_ONLY: &[(&str, &str)] = &[
    ("monster", "GiveHealth"),
    ("monster", "GiveAmmo"),
    ("monster", "OnPickup"),
    ("monster", "OnLowAmmo"),
    ("monster", "OnOutOfAmmo"),
    ("monster", "GiveItem"),
    ("monster", "TakeItem"),
    ("monster", "CheckItem"),
    ("monster", "OnItemGiven"),
    ("monster", "OnItemTaken"),
    ("monster", "OnHasItem"),
    ("monster", "OnItemMissing"),
    ("prop", "OnRotateBeat"),
    ("prop_physics", "OnRotateBeat"),
    ("propphysics", "OnRotateBeat"),
    ("playerstart", "OnKeyDown"),
    ("playerstart", "OnKeyUp"),
    ("portal", "RimLightOn"),
    ("portal", "RimLightOff"),
    ("portal", "LightThroughOn"),
    ("portal", "LightThroughOff"),
    ("portal", "DoorOfLightOn"),
    ("portal", "DoorOfLightOff"),
    ("logic_camera", "ShowView"),
    ("logic_camera", "EndView"),
    ("section", "TurnOff"),
    ("section", "TurnOn"),
    ("section", "Toggle"),
    ("goal", "Add"),
    ("goal", "Subtract"),
    ("goal", "SetCount"),
    ("goal", "SetTarget"),
    ("goal", "Reset"),
];

/// Python's plugins: Tidy's two are Goal and Receptacle here, Deathmatch is
/// no part of Fio (PARITY.md, "Goals and receptacles").
fn ours(kind: &str) -> Option<&str> {
    match kind {
        "tidygoal" => Some("goal"),
        "tidyreceptacle" => Some("receptacle"),
        _ if kind.starts_with("deathmatch") => None,
        _ => Some(kind),
    }
}

fn rust_only(kind: &str, name: &str) -> bool {
    RUST_ONLY
        .iter()
        .any(|(k, n)| *k == kind && n.eq_ignore_ascii_case(name))
}

#[test]
fn every_types_inputs_and_outputs_are_pythons() {
    let f = fixture();
    let reg = IoRegistry::with_defaults();
    let types = list(f.get("types").unwrap());
    let mut differ = Vec::new();
    for t in types {
        let t = list(t);
        let Some(name) = ours(text(&t[0])) else {
            continue;
        };
        // The descriptions are read by a person: British spelling here.
        let british = |d: Vec<IoDef>| -> Vec<IoDef> {
            d.into_iter()
                .map(|d| IoDef { description: d.description.replace("color", "colour").replace("level change", "world change"), ..d })
                // What a Spawner does more here, its tooltips say.
                .map(|d| match (name, d.name.as_str()) {
                    // (With heat haze and dust, Rust's own: PARITY.md.)
                    ("effect", "SetEmitter") => IoDef {
                        description: d.description.replace("SPLASH, or MIST", "SPLASH, MIST, or DUST"),
                        ..d
                    },
                    ("logic_spawner", "SetTargetNode") => IoDef {
                        description: "Change spawn location: a PathNode, any other object by name or UUID, or !activator".into(),
                        ..d
                    },
                    ("logic_spawner", "OnSpawn") => IoDef { description: format!("{}; {{value}} in the parameter is its UUID", d.description), ..d },
                    ("playerstart", "OnPlayerDeath") | ("monster", "OnDeath" | "OnDamaged") => IoDef {
                        description: format!("{}; {{value}} in the parameter is who did it: a UUID, !player, or empty", d.description),
                        ..d
                    },
                    // (With what it can ask a LogicDice.)
                    ("goal" | "receptacle" | "logic_dice", _) | ("prop", "Reset") | ("logic_state", "GetValue" | "CopyValue") => IoDef {
                        description: reg
                            .get_inputs(name)
                            .iter()
                            .chain(reg.get_outputs(name))
                            .find(|o| o.name == d.name)
                            .map_or(d.description.clone(), |o| o.description.clone()),
                        ..d
                    },
                    // Tidy's, by its name here.
                    ("prop", "OnTidied") => reg.get_outputs("prop").iter().find(|o| o.name == "OnPutAway").cloned().unwrap_or(d),
                    _ => d,
                })
                .collect()
        };
        for (what, mut ours, theirs) in [
            (
                "inputs",
                reg.get_inputs(name).to_vec(),
                british(defs(&t[1])),
            ),
            (
                "outputs",
                reg.get_outputs(name).to_vec(),
                british(defs(&t[2])),
            ),
        ] {
            ours.retain(|d| !rust_only(name, &d.name));
            if ours != theirs {
                let names = |d: &[IoDef]| d.iter().map(|d| d.name.clone()).collect::<Vec<_>>();
                let odd: Vec<_> = theirs.iter().filter(|d| !ours.contains(d)).collect();
                differ.push(format!(
                    "{name} {what}: {:?}\n  Python {:?}\n  {odd:?}",
                    names(&ours),
                    names(&theirs)
                ));
            }
        }
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));
    let theirs: BTreeSet<&str> = types
        .iter()
        .filter_map(|t| ours(text(&list(t)[0])))
        .collect();
    let ours: BTreeSet<&str> = reg
        .types()
        .filter(|t| !["section", "logic_dice"].contains(t))
        .collect();
    assert_eq!(
        ours, theirs,
        "but for the sections and the dice, which Rust alone has"
    );
    for (from, to) in f.get("aliases").unwrap().as_object().unwrap().iter() {
        assert_eq!(io_type(from), text(to));
    }
    for g in list(f.get("generic").unwrap()) {
        assert!(is_generic_input(text(g)), "{g:?}");
    }
    let solid: BTreeSet<&str> = list(f.get("solid_tools").unwrap())
        .iter()
        .map(text)
        .collect();
    assert_eq!(
        SOLID_TOOL_TYPES.iter().copied().collect::<BTreeSet<_>>(),
        solid
    );
}

#[test]
fn a_group_offers_what_pythons_does() {
    let f = fixture();
    let reg = IoRegistry::with_defaults();
    for (pair, names) in f.get("groups").unwrap().as_object().unwrap().iter() {
        let names: Vec<&str> = list(names).iter().map(text).collect();
        let Some(kinds) = pair.split('+').map(ours).collect::<Option<Vec<&str>>>() else {
            continue;
        };
        let mut had = reg.group_input_names(kinds.iter().copied());
        had.retain(|n| names.contains(&n.as_str()) || !kinds.iter().any(|kind| rust_only(kind, n)));
        assert_eq!(had, names, "{pair}");
    }
}

#[test]
fn the_same_inputs_have_code_behind_them() {
    let f = fixture();
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let ours: BTreeSet<(&str, &str)> = io.handler_keys().collect();
    let theirs: BTreeSet<(&str, &str)> = list(f.get("handlers").unwrap())
        .iter()
        .map(|k| (text(&list(k)[0]), text(&list(k)[1])))
        .collect();
    let missing: Vec<_> = theirs.difference(&ours).collect();
    let extra: Vec<_> = ours
        .difference(&theirs)
        .filter(|(kind, name)| !rust_only(kind, name))
        // (Tidy registers its own as it is switched on.)
        .filter(|(kind, name)| {
            !matches!(
                (*kind, *name),
                ("goal" | "receptacle" | "logic_dice", _) | ("prop", "reset")
            )
        })
        .collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing {missing:?}\nextra {extra:?}"
    );
}
