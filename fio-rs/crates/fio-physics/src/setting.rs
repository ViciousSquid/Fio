//! The Physics setting, Off or Soma (`engine/physics/setting.py`).

pub const PHYSICS_MODES: [&str; 2] = ["off", "soma"];
pub const PHYSICS_MODE_LABELS: [(&str, &str); 2] = [("off", "Off"), ("soma", "Soma")];
pub const DEFAULT_PHYSICS_MODE: &str = "soma";

pub fn default_physics_mode() -> &'static str {
    DEFAULT_PHYSICS_MODE
}

/// A saved setting value, as Python sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum ModeValue<'a> {
    Bool(bool),
    Text(&'a str),
    None,
}

/// `normalise_physics_mode(value)`.
pub fn normalise_physics_mode(value: ModeValue<'_>) -> &'static str {
    let default = default_physics_mode();
    let text = match value {
        ModeValue::Bool(b) => return if b { default } else { "off" },
        ModeValue::Text(t) => t.trim().to_lowercase(),
        ModeValue::None => String::new(),
    };
    for (mode, label) in PHYSICS_MODE_LABELS {
        if text == mode || text == label.to_lowercase() {
            return mode;
        }
    }
    if matches!(text.as_str(), "false" | "no" | "0" | "none") {
        return "off";
    }
    default
}

/// `physics_mode_from(config)`, given the `[Settings]` entries
/// `physics` (legacy switch) and `physics_mode`, each `None` when absent.
pub fn physics_mode_from(legacy: Option<&str>, mode: Option<&str>) -> &'static str {
    let legacy = legacy.map(|v| normalise_physics_mode(ModeValue::Text(v)));
    if legacy == Some("off") {
        return "off";
    }
    if let Some(m) = mode {
        return normalise_physics_mode(ModeValue::Text(m));
    }
    if let Some(l) = legacy {
        return l;
    }
    default_physics_mode()
}

#[cfg(test)]
mod tests {
    use super::*;

    // engine/physics/setting.py's documented rules: labels, the old boolean
    // switch, and the legacy key overriding the dropdown when off.
    // (tests/physics/test_physics_switch.py drives them through a Qt session,
    // which is not headless.)
    #[test]
    fn normalises_modes_labels_and_legacy_switch() {
        assert_eq!(normalise_physics_mode(ModeValue::Text("Soma")), "soma");
        assert_eq!(normalise_physics_mode(ModeValue::Text(" OFF ")), "off");
        assert_eq!(normalise_physics_mode(ModeValue::Bool(true)), "soma");
        assert_eq!(normalise_physics_mode(ModeValue::Bool(false)), "off");
        assert_eq!(normalise_physics_mode(ModeValue::Text("0")), "off");
        assert_eq!(normalise_physics_mode(ModeValue::Text("nonsense")), "soma");
        assert_eq!(normalise_physics_mode(ModeValue::None), "soma");
        assert_eq!(physics_mode_from(Some("False"), Some("soma")), "off");
        assert_eq!(physics_mode_from(Some("True"), Some("off")), "off");
        assert_eq!(physics_mode_from(None, Some("Soma")), "soma");
        assert_eq!(physics_mode_from(Some("on"), None), "soma");
        assert_eq!(physics_mode_from(None, None), "soma");
    }
}
