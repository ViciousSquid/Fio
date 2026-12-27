//! The table of what each type of entity takes and gives. (Every type's
//! inputs and outputs are held by `tests/fio-diff/tests/io_table.rs`.)

use fio_logic::registry::{io_type, is_generic_input, IoRegistry, SOLID_TOOL_TYPES};

#[test]
fn old_names_and_what_all_take() {
    assert_eq!(io_type("prop_physics"), "prop");
    assert_eq!(io_type("door"), "door");
    for input in [
        "enable",
        "disable",
        "hide",
        "show",
        "togglevisibility",
        "kill",
        "settint",
        "cleartint",
    ] {
        assert!(is_generic_input(input), "{input}");
    }
    assert!(!is_generic_input("open"));
    let mut solid = SOLID_TOOL_TYPES.to_vec();
    solid.sort_unstable();
    assert_eq!(solid, ["clip", "nodraw"]);
}

/// A group takes what any of its members takes, each once, in their order.
#[test]
fn a_group_takes_what_its_members_take() {
    let reg = IoRegistry::with_defaults();
    let both = reg.group_input_names(["trigger", "door"].into_iter());
    for kind in ["trigger", "door"] {
        for name in reg.group_input_names([kind].into_iter()) {
            assert_eq!(
                both.iter().filter(|n| **n == name).count(),
                1,
                "{kind} {name}"
            );
        }
    }
    let at = |name: &str| both.iter().position(|n| n == name);
    assert!(at("TouchTest") < at("Open") && at("Open").is_some());
}
