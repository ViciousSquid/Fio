//! `editor/io_handlers.py`: the input handlers per entity type.
//!
//! [`register_all_input_handlers`] registers exactly the `(type, input)`
//! pairs the Python registers. The ones that are pure logic -- relays,
//! gates, timers, LogicState, path nodes, trigger flags and Once bookkeeping,
//! command entities, light state/brightness/colour/shadows/fades, monster
//! property inputs, door/mover property inputs, brush and Thing visibility,
//! tint and glow, spawner settings, decal text -- run here. The rest touch a
//! runtime this crate does not own (door and mover motion, sounds, props,
//! effects, portals, cameras, gravity volumes, light paths, shakes, level
//! changes, spawning, decal fonts/tints, teleporting) and are registered as
//! [`Handler::Host`]: the dispatcher calls [`IoHost::handle_input`].

use fio_json::{Map, Value};

use crate::manager::{
    authored_flag, set_authored_flag, EntityRef, Handler, HostEvent, IoHost, IoManager,
    NativeHandler,
};
use crate::pystr::{
    float_to_pyint, py_float_parse, py_int_parse, py_isspace, py_str, py_strip, PyInt,
};
use crate::store::{object_key, WriteResult};
use crate::timing::FadeDuration;
use crate::values::{
    self, format_value, out_of_range, split_comparison, split_typed_key, Num, StateValue,
};

type R = Result<(), String>;

fn props(host: &dyn IoHost, e: EntityRef) -> Result<&Map, String> {
    host.props(e)
        .ok_or_else(|| "entity has no properties".to_string())
}
fn set(host: &mut dyn IoHost, e: EntityRef, key: &str, v: Value) -> R {
    host.props_mut(e)
        .ok_or_else(|| "entity has no properties".to_string())?
        .insert(key, v);
    Ok(())
}
fn pop(host: &mut dyn IoHost, e: EntityRef, key: &str) {
    if let Some(p) = host.props_mut(e) {
        p.remove(key);
    }
}
fn get_truthy(host: &dyn IoHost, e: EntityRef, key: &str) -> bool {
    host.props(e)
        .and_then(|p| p.get(key))
        .map(Value::truthy)
        .unwrap_or(false)
}
fn name_of(host: &dyn IoHost, e: EntityRef) -> String {
    match host.props(e).and_then(|p| p.get("name")) {
        Some(v) => py_str(v),
        None => "unnamed".into(),
    }
}

/// `_finite(param)`: `float(param)` refusing NaN and infinity.
pub fn finite(param: &str) -> Option<f64> {
    py_float_parse(param).filter(|f| f.is_finite())
}

/// An integer as a JSON value (a Python int may exceed 64 bits).
fn int_value_from_float(f: f64) -> Value {
    match float_to_pyint(f) {
        Ok(PyInt::Small(i)) if i >= i64::MIN as i128 && i <= i64::MAX as i128 => {
            Value::Int(i as i64)
        }
        _ => Value::BigInt(format!("{:.0}", f.trunc()).into()),
    }
}

/// `int(text)` as a JSON value, keeping a huge integer's digits.
pub fn int_value_from_text(text: &str) -> Option<Value> {
    match py_int_parse(text)? {
        PyInt::Small(i) if i >= i64::MIN as i128 && i <= i64::MAX as i128 => {
            Some(Value::Int(i as i64))
        }
        _ => {
            // Normalise the digits the way str(int(text)) would.
            let t: String = text
                .chars()
                .filter(|c| !py_isspace(*c) && *c != '_')
                .collect();
            let neg = t.starts_with('-');
            let digits: String = t
                .trim_start_matches(['+', '-'])
                .chars()
                .map(|c| char::from(b'0' + crate::pystr::decimal_value(c).unwrap_or(0) as u8))
                .collect();
            let digits = digits.trim_start_matches('0');
            Some(Value::BigInt(
                format!("{}{}", if neg { "-" } else { "" }, digits).into(),
            ))
        }
    }
}

fn split_ws(s: &str) -> Vec<&str> {
    s.split(py_isspace).filter(|p| !p.is_empty()).collect()
}

// ===========================================================================
// Registration
// ===========================================================================

/// Inputs implemented by the host, by type.
const HOST_INPUTS: &[(&str, &[&str])] = &[
    ("light", &["startpath", "stoppath", "togglepath"]),
    (
        "effect",
        &[
            "settype",
            "setfiretexture",
            "setorbtexture",
            "setcustomgif",
            "setloop",
            "setemitter",
            "explode",
        ],
    ),
    ("door", &["open", "close", "toggle", "stop", "reverse"]),
    (
        "mover",
        &[
            "open",
            "close",
            "setposition",
            "reverse",
            "followpath",
            "movetopathnode",
            "stoppath",
        ],
    ),
    ("trigger", &["teleport"]),
    (
        "gravity",
        &[
            "enable",
            "disable",
            "toggle",
            "setgravity",
            "flipgravity",
            "setstrength",
            "setblendtime",
        ],
    ),
    ("section", &["turnon", "turnoff", "toggle"]),
    (
        "speaker",
        &["playsound", "stopsound", "toggle", "setvolume"],
    ),
    (
        "prop",
        &[
            "explode",
            "damage",
            "enable",
            "disable",
            "collect",
            "respawn",
            "setvalue",
            "wake",
            "drop",
            "startrotate",
            "stoprotate",
            "togglerotate",
            "reverserotate",
            "setrotatespeed",
            "reset",
        ],
    ),
    ("levelchanger", &["changelevel", "trigger"]),
    (
        "logic_camera",
        &[
            "start", "stop", "pause", "resume", "setspeed", "lookat", "showview", "endview",
        ],
    ),
    ("logic_spawner", &["spawn", "setspawntype"]),
    ("shake", &["shake", "stop"]),
    (
        "portal",
        &[
            "enable",
            "disable",
            "toggle",
            "setcolor",
            "settarget",
            "showrim",
            "hiderim",
            "rimlighton",
            "rimlightoff",
            "lightthroughon",
            "lightthroughoff",
            "dooroflighton",
            "dooroflightoff",
            "setwidth",
            "setheight",
        ],
    ),
    ("decal", &["settint", "setfont", "settextcolor"]),
    ("receptacle", &["enable", "disable", "reset"]),
    (
        "goal",
        &[
            "add",
            "subtract",
            "setcount",
            "settarget",
            "reset",
            "enable",
            "disable",
        ],
    ),
    (
        crate::swap::SWAP,
        &["swap", "swapto", "next", "restore", "enable", "disable"],
    ),
];

/// `register_all_input_handlers(io_manager)`.
pub fn register_all_input_handlers(io: &mut IoManager) {
    let native: &[(&str, &str, NativeHandler)] = &[
        // light
        ("light", "turnon", light_turn_on),
        ("light", "turnoff", light_turn_off),
        ("light", "toggle", light_toggle),
        ("light", "setbrightness", light_set_brightness),
        ("light", "setcolor", light_set_color),
        ("light", "enableshadows", light_enable_shadows),
        ("light", "disableshadows", light_disable_shadows),
        ("light", "toggleshadows", light_toggle_shadows),
        ("light", "fadein", light_fade_in),
        ("light", "fadeout", light_fade_out),
        // door / mover properties
        ("door", "lock", door_lock),
        ("door", "unlock", door_unlock),
        ("door", "setspeed", door_set_speed),
        ("mover", "toggle", mover_toggle),
        ("mover", "enable", mover_enable),
        ("mover", "disable", mover_disable),
        ("mover", "stop", mover_disable),
        ("mover", "setspeed", mover_set_speed),
        ("mover", "setpathtarget", mover_set_path_target),
        // trigger
        ("trigger", "enable", relay_enable),
        ("trigger", "disable", relay_disable),
        ("trigger", "toggle", relay_toggle),
        ("trigger", "touchtest", trigger_touch_test),
        ("trigger", "reset", trigger_reset),
        ("trigger", "settargetnode", trigger_set_target_node),
        // relay
        ("logic_relay", "trigger", relay_trigger),
        ("logic_relay", "enable", relay_enable),
        ("logic_relay", "disable", relay_disable),
        ("logic_relay", "toggle", relay_toggle),
        ("logic_relay", "reset", relay_reset),
        ("logic_relay", "cancelpending", relay_cancel_pending),
        // gate
        ("logic_gate", "trigger", gate_trigger),
        ("logic_gate", "clearinput", gate_clear_input),
        ("logic_gate", "toggleinput", gate_toggle_input),
        ("logic_gate", "evaluate", gate_evaluate_input),
        ("logic_gate", "reset", gate_reset),
        ("logic_gate", "enable", relay_enable),
        ("logic_gate", "disable", relay_disable),
        ("logic_gate", "toggle", relay_toggle),
        // timer
        ("logic_timer", "enable", timer_enable),
        ("logic_timer", "disable", timer_disable),
        ("logic_timer", "start", timer_enable),
        ("logic_timer", "stop", timer_disable),
        ("logic_timer", "toggle", timer_toggle),
        ("logic_timer", "firetimer", timer_fire),
        ("logic_timer", "settime", timer_set_time),
        ("logic_timer", "resettimer", timer_reset),
        ("logic_timer", "setscreentext", timer_set_screen_text),
        ("logic_timer", "showonscreen", timer_show_on_screen),
        ("logic_timer", "hideonscreen", timer_hide_on_screen),
        ("logic_timer", "toggleonscreen", timer_toggle_on_screen),
        // path node
        ("path_node", "toggle", relay_toggle),
        // monster
        ("monster", "kill", monster_kill),
        ("monster", "enable", relay_enable),
        ("monster", "disable", relay_disable),
        ("monster", "wake", monster_wake),
        ("monster", "sleep", monster_sleep),
        ("monster", "sethealth", monster_set_health),
        ("monster", "givehealth", monster_give_health),
        ("monster", "giveammo", monster_give_ammo),
        ("monster", "giveitem", monster_give_item),
        ("monster", "takeitem", monster_take_item),
        ("monster", "checkitem", monster_check_item),
        ("monster", "respawn", monster_respawn),
        ("monster", "settarget", monster_set_target),
        // brush
        ("brush", "toggle", brush_toggle_solid),
        // logic command
        ("logic_command", "runcommand", command_run),
        ("logic_command", "trigger", command_run),
        ("logic_command", "setcommand", command_set),
        ("logic_command", "enable", relay_enable),
        ("logic_command", "disable", relay_disable),
        // spawner
        ("logic_spawner", "enable", relay_enable),
        ("logic_spawner", "disable", relay_disable),
        ("logic_spawner", "settargetnode", spawner_set_target),
        ("logic_spawner", "toggle", relay_toggle),
        ("logic_spawner", "setspawncount", spawner_set_count),
        ("logic_spawner", "setmaxspawn", spawner_set_max),
        ("logic_spawner", "resetcount", spawner_reset_count),
        // decal
        ("decal", "settext", decal_set_text),
        ("decal", "cleartext", decal_clear_text),
    ];
    for (t, i, f) in native {
        io.register_input_handler(t, i, Handler::Native(*f));
    }
    for btype in ["brush", "door", "mover"] {
        io.register_input_handler(btype, "glowon", Handler::Native(brush_glow_on));
        io.register_input_handler(btype, "glowoff", Handler::Native(brush_glow_off));
        io.register_input_handler(btype, "toggleglow", Handler::Native(brush_toggle_glow));
    }
    for btype in ["brush", "door", "mover", "trigger"] {
        io.register_input_handler(btype, "hide", Handler::Native(brush_hide));
        io.register_input_handler(btype, "show", Handler::Native(brush_show));
        io.register_input_handler(btype, "togglevisibility", Handler::Native(brush_toggle_vis));
        io.register_input_handler(btype, "settint", Handler::Native(brush_set_tint));
        io.register_input_handler(btype, "cleartint", Handler::Native(brush_clear_tint));
    }
    for ttype in ["monster", "light", "speaker", "prop"] {
        io.register_input_handler(ttype, "hide", Handler::Native(thing_hide));
        io.register_input_handler(ttype, "show", Handler::Native(thing_show));
        io.register_input_handler(ttype, "togglevisibility", Handler::Native(thing_toggle_vis));
    }
    for (name, f) in STATE_INPUTS {
        io.register_input_handler("logic_state", name, Handler::Native(*f));
    }
    for (name, f) in crate::dice::INPUTS {
        io.register_input_handler(crate::dice::DICE, name, Handler::Native(f));
    }
    register_host_inputs(io, HOST_INPUTS);
}

fn register_host_inputs(io: &mut IoManager, table: &[(&str, &[&str])]) {
    for (t, inputs) in table {
        for i in *inputs {
            io.register_input_handler(t, i, Handler::Host);
        }
    }
}

// ===========================================================================
// Light
// ===========================================================================

fn light_turn_on(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "state", Value::Str("on".into()))?;
    io.fire_output(host, e, "OnTurnedOn", None, None);
    Ok(())
}
fn light_turn_off(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "state", Value::Str("off".into()))?;
    io.fire_output(host, e, "OnTurnedOff", None, None);
    Ok(())
}
fn light_is_on(host: &dyn IoHost, e: EntityRef) -> bool {
    match host.props(e).and_then(|p| p.get("state")) {
        None => true,
        Some(Value::Str(s)) => s == "on",
        Some(_) => false,
    }
}
fn light_toggle(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if light_is_on(host, e) {
        light_turn_off(io, host, e, p)
    } else {
        light_turn_on(io, host, e, p)
    }
}
fn light_set_brightness(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let value = if p.is_empty() {
        1.0
    } else {
        match finite(p) {
            Some(v) => v,
            None => return Ok(()),
        }
    };
    // max(0.0, min(10.0, value))
    let m = if value < 10.0 { value } else { 10.0 };
    let v = if m > 0.0 { m } else { 0.0 };
    set(host, e, "intensity", Value::Float(v))
}
/// The colour a Light shines in, 0 to 1.
fn lit_colour(p: Option<&Map>) -> [f32; 3] {
    match p.and_then(|p| p.get("colour")).and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => {
            [0, 1, 2].map(|i| (a[i].as_f64().unwrap_or(255.0) / 255.0).clamp(0.0, 1.0) as f32)
        }
        _ => [1.0; 3],
    }
}
fn light_set_color(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let parts = split_ws(p);
    if parts.len() >= 3 {
        let (Some(r), Some(g), Some(b)) = (
            int_value_from_text(parts[0]),
            int_value_from_text(parts[1]),
            int_value_from_text(parts[2]),
        ) else {
            return Ok(());
        };
        let had = lit_colour(host.props(e));
        set(host, e, "colour", Value::Array(vec![r, g, b]))?;
        if lit_colour(host.props(e)) != had {
            host.light_colour_was(e, had);
        }
    }
    Ok(())
}
fn light_shadows_on(host: &dyn IoHost, e: EntityRef) -> bool {
    match host.props(e).and_then(|p| p.get("casts_shadows")) {
        None => false,
        Some(Value::Str(s)) => matches!(
            py_strip(s).to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
    }
}
fn light_enable_shadows(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "casts_shadows", Value::Bool(true))?;
    io.fire_output(host, e, "OnShadowsEnabled", None, None);
    Ok(())
}
fn light_disable_shadows(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "casts_shadows", Value::Bool(false))?;
    io.fire_output(host, e, "OnShadowsDisabled", None, None);
    Ok(())
}
fn light_toggle_shadows(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if light_shadows_on(host, e) {
        light_disable_shadows(io, host, e, p)
    } else {
        light_enable_shadows(io, host, e, p)
    }
}
fn fade_duration(p: &str) -> FadeDuration<'_> {
    if p.is_empty() {
        FadeDuration::Seconds(1.0)
    } else {
        FadeDuration::Text(p)
    }
}
fn light_fade_in(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let target = {
        let pr = props(host, e)?.clone();
        io.timing.light_nominal_intensity(e, &pr)?
    };
    if !light_is_on(host, e) {
        set(host, e, "intensity", Value::Float(0.0))?;
    }
    set(host, e, "state", Value::Str("on".into()))?;
    io.start_light_fade(host, e, target, fade_duration(p), false)?;
    io.fire_output(host, e, "OnTurnedOn", None, None);
    Ok(())
}
fn light_fade_out(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    {
        let pr = props(host, e)?.clone();
        io.timing.light_nominal_intensity(e, &pr)?;
    }
    io.start_light_fade(host, e, 0.0, fade_duration(p), true)
}

// ===========================================================================
// Door / mover properties
// ===========================================================================

fn door_lock(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "door_locked", Value::Bool(true))
}
fn door_unlock(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "door_locked", Value::Bool(false))
}
fn door_set_speed(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let v = if p.is_empty() {
        128.0
    } else {
        match finite(p) {
            Some(v) => v,
            None => return Ok(()),
        }
    };
    set(host, e, "speed", Value::Float(v))
}
fn mover_toggle(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let on = get_truthy(host, e, "start_on");
    set(host, e, "start_on", Value::Bool(!on))
}
fn mover_enable(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "start_on", Value::Bool(true))
}
fn mover_disable(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "start_on", Value::Bool(false))
}
fn mover_set_speed(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let v = if p.is_empty() {
        64.0
    } else {
        match finite(p) {
            Some(v) => {
                if v > 0.0 {
                    v
                } else {
                    0.0
                }
            }
            None => return Ok(()),
        }
    };
    set(host, e, "speed", Value::Float(v))
}
fn mover_set_path_target(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if !p.is_empty() {
        set(host, e, "path_target", Value::Str(p.into()))?;
    }
    Ok(())
}

// ===========================================================================
// Trigger
// ===========================================================================

fn trigger_touch_test(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    // (Fio 3.6 asks for the player only. A monster or a Prop that the trigger
    // is for counts as well: a lift takes along whoever stands in it.)
    if host.player_inside_trigger(e) == Some(true) || io.triggers.touched_by_thing(e) {
        let pr = props(host, e)?.clone();
        if !io.triggers.claim_once(e, &pr) {
            return Ok(());
        }
        io.fire_output(host, e, "OnTrigger", None, None);
    }
    Ok(())
}
fn trigger_reset(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let pr = props(host, e)?.clone();
    io.triggers.rearm(e, &pr);
    let name = name_of(host, e);
    host.log("Trigger", &format!("Reset trigger '{}'", name));
    Ok(())
}
fn trigger_set_target_node(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if !p.is_empty() {
        set(host, e, "target_node", Value::Str(p.into()))?;
    }
    Ok(())
}

// ===========================================================================
// LogicRelay (and the shared enable/disable/toggle)
// ===========================================================================

fn relay_trigger(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if authored_flag(host.props(e), "disabled", false) {
        return Ok(());
    }
    if get_truthy(host, e, "fire_once") {
        if get_truthy(host, e, "_relay_fired") {
            return Ok(());
        }
        set(host, e, "_relay_fired", Value::Bool(true))?;
    }
    io.fire_output(
        host,
        e,
        "OnTrigger",
        if p.is_empty() { None } else { Some(p) },
        None,
    );
    Ok(())
}
fn relay_reset(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    pop(host, e, "_relay_fired");
    Ok(())
}
fn relay_enable(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set_authored_flag(host, e, "disabled", false);
    Ok(())
}
fn relay_disable(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set_authored_flag(host, e, "disabled", true);
    Ok(())
}
fn relay_toggle(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let d = authored_flag(host.props(e), "disabled", false);
    set_authored_flag(host, e, "disabled", !d);
    Ok(())
}
fn relay_cancel_pending(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let relay_name = host
        .props(e)
        .and_then(|p| p.get("name"))
        .map(py_str)
        .unwrap_or_default();
    // Its own events, by its UUID: another relay of the same name keeps its.
    let id = host
        .props(e)
        .and_then(|p| p.get("id"))
        .map(py_str)
        .unwrap_or_default();
    let own = |ev: &crate::PendingEvent| {
        if id.is_empty() || ev.source_id.is_empty() {
            ev.source_name == relay_name
        } else {
            ev.source_id == id
        }
    };
    let cancelled = io.cancel_pending(own);
    if cancelled > 0 {
        host.log(
            "IO",
            &format!(
                "LogicRelay '{}': cancelled {} pending event(s)",
                relay_name, cancelled
            ),
        );
    }
    Ok(())
}

// ===========================================================================
// LogicGate
// ===========================================================================

fn id_or_name(p: &Map) -> String {
    match p.get("id") {
        Some(v) if v.truthy() => py_str(v),
        _ => match p.get("name") {
            None | Some(Value::Null) => String::new(),
            Some(v) => py_str(v),
        },
    }
}

/// `_gate_evaluate(entity, logic)`: test and fire OnTrigger / OnFalse.
pub fn gate_evaluate(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
) -> Result<bool, String> {
    let pr = props(host, e)?;
    let key = id_or_name(pr);
    let name = pr.get("name").map(py_str).unwrap_or_default();
    let id = pr.get("id").map(py_str).unwrap_or_default();
    let logic_type = pr
        .get("logic_type")
        .map(py_str)
        .unwrap_or_else(|| "AND".into())
        .to_uppercase();
    let active = io.gate_inputs.get(&key).map(|s| s.len()).unwrap_or(0);
    let expected = host
        .count_incoming_connections(&name, &id, "Trigger")
        .max(1);
    let result = match logic_type.as_str() {
        "AND" => active >= expected,
        "OR" => active > 0,
        "XOR" => active == 1,
        "NAND" => active < expected,
        "NOR" => active == 0,
        _ => {
            host.log(
                "Error",
                &format!(
                    "LogicGate '{}': unknown type '{}' — treating as OR",
                    name, logic_type
                ),
            );
            active > 0
        }
    };
    io.fire_output(
        host,
        e,
        if result { "OnTrigger" } else { "OnFalse" },
        None,
        None,
    );
    Ok(result)
}

#[derive(Clone, Copy)]
enum GateMode {
    Assert,
    Clear,
    Flip,
}

fn gate_signal(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
    p: &str,
    mode: GateMode,
) -> R {
    if authored_flag(host.props(e), "disabled", false) {
        return Ok(());
    }
    let key = id_or_name(props(host, e)?);
    let mut source = py_strip(p).to_string();
    if source.is_empty() {
        source = io.current_source_id().to_string();
        if source.is_empty() {
            source = "anonymous".into();
        }
    }
    let signals = io.gate_inputs.entry(key).or_default();
    match mode {
        GateMode::Assert => {
            signals.insert(source);
        }
        GateMode::Clear => {
            signals.remove(&source);
        }
        GateMode::Flip => {
            if !signals.remove(&source) {
                signals.insert(source);
            }
        }
    }
    gate_evaluate(io, host, e)?;
    Ok(())
}
fn gate_trigger(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    gate_signal(io, host, e, p, GateMode::Assert)
}
fn gate_clear_input(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    gate_signal(io, host, e, p, GateMode::Clear)
}
fn gate_toggle_input(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    gate_signal(io, host, e, p, GateMode::Flip)
}
fn gate_evaluate_input(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    if authored_flag(host.props(e), "disabled", false) {
        return Ok(());
    }
    gate_evaluate(io, host, e)?;
    Ok(())
}
fn gate_reset(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let key = id_or_name(props(host, e)?);
    io.gate_inputs.remove(&key);
    Ok(())
}

// ===========================================================================
// LogicTimer
// ===========================================================================

fn timer_enable(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "timer_enabled", Value::Bool(true))?;
    let pr = props(host, e)?.clone();
    io.timing.arm_timer(&pr);
    Ok(())
}
fn timer_disable(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "timer_enabled", Value::Bool(false))
}
fn timer_toggle(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if get_truthy(host, e, "timer_enabled") {
        timer_disable(io, host, e, p)
    } else {
        timer_enable(io, host, e, p)
    }
}
fn timer_fire(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    io.fire_output(host, e, "OnTimer", None, None);
    Ok(())
}
fn timer_set_time(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if let Some(v) = finite(p) {
        set(
            host,
            e,
            "interval",
            Value::Float(if v > 0.01 { v } else { 0.01 }),
        )?;
    }
    Ok(())
}
fn timer_reset(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let pr = props(host, e)?.clone();
    io.timing.arm_timer(&pr);
    Ok(())
}
fn timer_set_screen_text(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    set(host, e, "screen_text", Value::Str(p.into()))
}
fn timer_show_on_screen(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "show_on_screen", Value::Bool(true))
}
fn timer_hide_on_screen(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "show_on_screen", Value::Bool(false))
}
fn timer_toggle_on_screen(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let on = get_truthy(host, e, "show_on_screen");
    set(host, e, "show_on_screen", Value::Bool(!on))
}

// ===========================================================================
// Monster
// ===========================================================================

fn monster_kill(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "_kill", Value::Bool(true))?;
    io.fire_output(host, e, "OnDeath", None, None);
    Ok(())
}
fn monster_wake(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "awake", Value::Bool(true))?;
    set(host, e, "triggered", Value::Bool(false))
}
fn monster_sleep(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "awake", Value::Bool(false))?;
    set(host, e, "triggered", Value::Bool(true))
}
fn monster_set_health(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    match finite(p) {
        Some(v) => set(host, e, "health", int_value_from_float(v)),
        None => {
            host.log(
                "Error",
                &format!("Monster.SetHealth: bad parameter '{}'", p),
            );
            Ok(())
        }
    }
}
/// `GiveHealth` / `GiveAmmo`: up to what it began with, as a pickup would.
fn monster_give(host: &mut dyn IoHost, e: EntityRef, p: &str, health: bool) -> R {
    let Some(v) = finite(p) else {
        host.log(
            "Error",
            &format!(
                "Monster.Give{}: bad parameter '{p}'",
                if health { "Health" } else { "Ammo" }
            ),
        );
        return Ok(());
    };
    let (key, default) = if health {
        ("health", 100)
    } else {
        ("ammo", 20)
    };
    if get_truthy(host, e, "dead") || (!health && !get_truthy(host, e, "limited_ammo")) {
        return Ok(());
    }
    let full = host
        .monster_began_with(e)
        .map_or(i64::MAX, |(h, a)| if health { h } else { a });
    let has = host
        .props(e)
        .and_then(|p| p.get(key))
        .and_then(|v| finite(&py_str(v)))
        .map_or(default, |v| v as i64);
    // One over what it began with (SetHealth) loses nothing by it.
    let now = has.saturating_add((v as i64).max(0)).min(full.max(has));
    set(host, e, key, Value::Int(now))
}
fn monster_give_health(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    monster_give(host, e, p, true)
}
fn monster_give_ammo(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    monster_give(host, e, p, false)
}
/// "gold" or "gold 5": an item's name, and how many (1).
fn item_and_count(p: &str) -> Option<(&str, i64)> {
    let p = py_strip(p);
    let (name, n) = match p.rsplit_once(char::is_whitespace) {
        Some((name, n)) if n.parse::<i64>().is_ok() => (py_strip(name), n.parse().unwrap()),
        _ => (p, 1),
    };
    (!name.is_empty() && n > 0).then_some((name, n))
}
#[derive(Clone, Copy, PartialEq)]
enum ItemWork {
    Give,
    Take,
    Check,
}
/// `GiveItem`, `TakeItem` (all it is asked for or nothing), `CheckItem`.
fn monster_item(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
    p: &str,
    work: ItemWork,
) -> R {
    let Some((name, n)) = item_and_count(p) else {
        host.log(
            "Error",
            &format!("Monster item: '{p}' is not a name, or a name and a count"),
        );
        return Ok(());
    };
    let Some(has) = host.monster_item(e, name, 0) else {
        let who = name_of(host, e);
        host.log("IO", &format!("{who} has no inventory: '{name}' ignored"));
        return Ok(());
    };
    let output = match work {
        ItemWork::Give if get_truthy(host, e, "dead") => return Ok(()),
        ItemWork::Give => "OnItemGiven",
        _ if has < n => "OnItemMissing",
        ItemWork::Take => "OnItemTaken",
        ItemWork::Check => "OnHasItem",
    };
    match output {
        "OnItemGiven" => host.monster_item(e, name, n),
        "OnItemTaken" => host.monster_item(e, name, -n),
        _ => None,
    };
    io.fire_output(host, e, output, Some(name), None);
    Ok(())
}
fn monster_give_item(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    monster_item(io, host, e, p, ItemWork::Give)
}
fn monster_take_item(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    monster_item(io, host, e, p, ItemWork::Take)
}
fn monster_check_item(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    monster_item(io, host, e, p, ItemWork::Check)
}
fn monster_respawn(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let mut health: Option<Value> = if p.is_empty() {
        None
    } else {
        finite(p).map(int_value_from_float)
    };
    if health.is_none() {
        let id = host
            .props(e)
            .and_then(|p| p.get("id"))
            .map(py_str)
            .unwrap_or_default();
        health = host.monster_spawn_health(&id).map(Value::Int);
    }
    if let Some(h) = health {
        set(host, e, "health", h)?;
    }
    if get_truthy(host, e, "limited_ammo") {
        if let Some((_, ammo)) = host.monster_began_with(e) {
            set(host, e, "ammo", Value::Int(ammo))?;
        }
    }
    if get_truthy(host, e, "inventory_enabled") {
        match host.monster_began_carrying(e) {
            Some(carried) => set(host, e, "inventory", carried)?,
            None => pop(host, e, "inventory"),
        }
    }
    // (It was blown to pieces: it is whole again, and seen.)
    if get_truthy(host, e, "gibbed") {
        pop(host, e, "gibbed");
        set_authored_flag(host, e, "hidden", false);
    }
    for k in ["dead", "is_shooting", "_aggro_target", "_kill"] {
        pop(host, e, k);
    }
    let triggered = get_truthy(host, e, "triggered");
    let wake_on_sight = host
        .props(e)
        .and_then(|p| p.get("wake_on_sight"))
        .map(Value::truthy)
        .unwrap_or(true);
    set(host, e, "awake", Value::Bool(!(triggered || wake_on_sight)))?;
    io.fire_output(host, e, "OnRespawn", None, None);
    Ok(())
}
fn monster_set_target(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    set(host, e, "target_name", Value::Str(py_strip(p).to_string()))
}

// ===========================================================================
// Brush and Thing visibility, tint, glow
// ===========================================================================

fn brush_hide(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set_authored_flag(host, e, "hidden", true);
    host.mark_collision_dirty();
    let n = name_of(host, e);
    host.log("IO", &format!("Brush '{}' hidden", n));
    Ok(())
}
fn brush_show(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set_authored_flag(host, e, "hidden", false);
    host.mark_collision_dirty();
    let n = name_of(host, e);
    host.log("IO", &format!("Brush '{}' shown", n));
    Ok(())
}
fn brush_toggle_vis(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let h = authored_flag(host.props(e), "hidden", false);
    set_authored_flag(host, e, "hidden", !h);
    host.mark_collision_dirty();
    let n = name_of(host, e);
    let state = if get_truthy(host, e, "hidden") || host.parked(e).0 {
        "hidden"
    } else {
        "visible"
    };
    host.log("IO", &format!("Brush '{}' toggled → {}", n, state));
    Ok(())
}
fn brush_set_tint(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let parts = split_ws(p);
    if parts.len() >= 3 {
        match crate::manager::parse_tint(p) {
            Some(t) => {
                set(host, e, "tint", t)?;
            }
            None => host.log(
                "Error",
                &format!("SetTint: bad parameter '{}' — expected 'R G B'", p),
            ),
        }
    }
    Ok(())
}
fn brush_clear_tint(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    pop(host, e, "tint");
    Ok(())
}
fn set_glow(host: &mut dyn IoHost, e: EntityRef, glowing: bool) -> R {
    if glowing {
        pop(host, e, "glow_off");
    } else {
        set(host, e, "glow_off", Value::Bool(true))?;
    }
    let n = name_of(host, e);
    let has_glow =
        matches!(host.props(e).and_then(|p| p.get("shader")), Some(Value::Str(s)) if s == "Glow");
    if !has_glow {
        host.log(
            "IO",
            &format!(
                "Brush '{}' has no Glow shader: the glow input shows nothing",
                n
            ),
        );
    } else {
        host.log(
            "IO",
            &format!("Brush '{}' glow {}", n, if glowing { "on" } else { "off" }),
        );
    }
    Ok(())
}
fn brush_glow_on(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set_glow(host, e, true)
}
fn brush_glow_off(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set_glow(host, e, false)
}
fn brush_toggle_glow(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let off = get_truthy(host, e, "glow_off");
    set_glow(host, e, off)
}
fn brush_toggle_solid(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let d = authored_flag(host.props(e), "disabled", false);
    set_authored_flag(host, e, "disabled", !d);
    let n = name_of(host, e);
    let state = if authored_flag(host.props(e), "disabled", false) {
        "non-solid"
    } else {
        "solid"
    };
    host.log("IO", &format!("Brush '{}' toggled → {}", n, state));
    Ok(())
}
fn thing_hide(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set_authored_flag(host, e, "hidden", true);
    let n = name_of(host, e);
    host.log("IO", &format!("Entity '{}' hidden", n));
    Ok(())
}
fn thing_show(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let was_hidden = authored_flag(host.props(e), "hidden", false);
    set_authored_flag(host, e, "hidden", false);
    if was_hidden {
        host.wake_physics_body(e);
    }
    let n = name_of(host, e);
    host.log("IO", &format!("Entity '{}' shown", n));
    Ok(())
}
fn thing_toggle_vis(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    let was_hidden = authored_flag(host.props(e), "hidden", false);
    set_authored_flag(host, e, "hidden", !was_hidden);
    if was_hidden {
        host.wake_physics_body(e);
    }
    let n = name_of(host, e);
    let state = if get_truthy(host, e, "hidden") || host.parked(e).0 {
        "hidden"
    } else {
        "visible"
    };
    host.log("IO", &format!("Entity '{}' toggled → {}", n, state));
    Ok(())
}

// ===========================================================================
// LogicCommand, spawner settings, decal text
// ===========================================================================

fn command_run(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if get_truthy(host, e, "disabled") || host.parked(e).1 {
        return Ok(());
    }
    let raw = if !p.is_empty() {
        p.to_string()
    } else {
        match host.props(e).and_then(|pr| pr.get("command")) {
            Some(v) if v.truthy() => py_str(v),
            _ => String::new(),
        }
    };
    let cmd = py_strip(&raw).to_string();
    let n = host
        .props(e)
        .and_then(|p| p.get("name"))
        .map(py_str)
        .unwrap_or_default();
    if cmd.is_empty() {
        host.log("IO", &format!("LogicCommand '{}': no command to run.", n));
        return Ok(());
    }
    let cmd = match cmd.contains(crate::ACTIVATOR_TOKEN) {
        true => {
            let who = io.activator_word(host);
            cmd.split(' ')
                .map(|w| {
                    if w == crate::ACTIVATOR_TOKEN && !who.is_empty() {
                        &who
                    } else {
                        w
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
        false => cmd,
    };
    host.queue_console_command(&cmd);
    host.log("IO", &format!("LogicCommand '{}': queued '{}'", n, cmd));
    io.fire_output(host, e, "OnCommand", Some(&cmd), None);
    Ok(())
}
fn command_set(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    set(host, e, "command", Value::Str(py_strip(p).to_string()))
}
fn spawner_set_target(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if !p.is_empty() {
        set(host, e, "target_node", Value::Str(p.into()))?;
    }
    Ok(())
}
fn spawner_int(host: &mut dyn IoHost, e: EntityRef, p: &str, key: &str, low: i64) -> R {
    let n = host
        .props(e)
        .and_then(|p| p.get("name"))
        .map(py_str)
        .unwrap_or_default();
    let Some(f) = py_float_parse(py_strip(p)) else {
        host.log(
            "IO",
            &format!("LogicSpawner '{}': {} needs a number, not '{}'", n, key, p),
        );
        return Ok(());
    };
    let value = match float_to_pyint(f) {
        Ok(v) => v,
        Err(false) => {
            host.log(
                "IO",
                &format!("LogicSpawner '{}': {} needs a number, not '{}'", n, key, p),
            );
            return Ok(());
        }
        // int(inf) is an OverflowError, which the Python does not catch.
        Err(true) => return Err("cannot convert float infinity to integer".into()),
    };
    let v = match value {
        PyInt::Small(i) if i < low as i128 => Value::Int(low),
        PyInt::Small(i) if i <= i64::MAX as i128 => Value::Int(i as i64),
        PyInt::Huge(true) => Value::Int(low),
        _ => int_value_from_float(f),
    };
    set(host, e, key, v)
}
fn spawner_set_count(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    spawner_int(host, e, p, "spawn_count", 1)
}
fn spawner_set_max(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    spawner_int(host, e, p, "max_spawn", 0)
}
fn spawner_reset_count(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    pop(host, e, "_spawn_count");
    Ok(())
}
fn decal_set_text(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    set(host, e, "text", Value::Str(p.into()))?;
    let n = name_of(host, e);
    host.log("IO", &format!("Decal '{}' text set to '{}'", n, p));
    Ok(())
}
fn decal_clear_text(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    set(host, e, "text", Value::Str(String::new()))
}

// ===========================================================================
// LogicState
// ===========================================================================

/// `report_state_write(entity, logic, key, ok, changed, stored)`: the
/// outputs one write implies.
pub fn report_state_write(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
    key: &str,
    w: &WriteResult,
) {
    if !w.ok {
        io.fire_output(host, e, "OnStoreFull", Some(key), None);
        return;
    }
    let stored = w.stored.clone().unwrap_or(StateValue::Null);
    let payload = format!("{}={}", key, format_value(&stored));
    io.fire_output(host, e, "OnValueSet", Some(&payload), None);
    if w.changed {
        io.fire_output(host, e, "OnValueChanged", Some(&payload), None);
        let store = host
            .logic_state(e)
            .map(|s| s.store_name())
            .unwrap_or_default();
        host.emit(HostEvent::StateChanged {
            store,
            key: key.to_string(),
            value: stored,
            entity: Some(e),
        });
    }
}

fn no_store() -> String {
    "entity is not a LogicState".to_string()
}

/// A key no store holds, worked out as it is asked: a LogicDice's result, or
/// what the host knows of the activator.
fn state_live(io: &IoManager, host: &dyn IoHost, key: &str) -> Option<StateValue> {
    crate::dice::asked_by_name(host, key).or_else(|| host.live_value(&io.activator_word(host), key))
}

/// `_state_pair(param)`: `key=value`, a bare key meaning `"1"`.
fn state_pair(p: &str) -> (String, String) {
    match p.split_once('=') {
        Some((k, v)) => (py_strip(k).to_string(), py_strip(v).to_string()),
        None => (py_strip(p).to_string(), "1".to_string()),
    }
}

/// `_state_operand(param, default)`: `key,amount`, a bare key meaning the
/// default (an integer, not text).
fn state_operand(p: &str) -> (String, Option<String>) {
    match p.split_once(',') {
        Some((k, v)) => (py_strip(k).to_string(), Some(py_strip(v).to_string())),
        None => (py_strip(p).to_string(), None),
    }
}

fn state_unstorable(value: &str, value_type: Option<&str>) -> bool {
    if value_type == Some("string") {
        return false;
    }
    out_of_range(&StateValue::Str(value.into()))
}

fn state_branch(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
    result: bool,
    payload: &str,
) {
    if result {
        io.fire_output(host, e, "OnTrue", Some(payload), None);
        io.fire_output(host, e, "OnCompareTrue", Some(payload), None);
    } else {
        io.fire_output(host, e, "OnFalse", Some(payload), None);
        io.fire_output(host, e, "OnCompareFalse", Some(payload), None);
    }
}

fn state_setvalue(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let (key, value) = state_pair(p);
    let (key, vt) = split_typed_key(&key);
    if state_unstorable(&value, vt) {
        report_state_write(io, host, e, &key, &WriteResult::refused());
        return Ok(());
    }
    let w = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .apply_value(&key, &StateValue::Str(value), vt)
        .checked()?;
    report_state_write(io, host, e, &key, &w);
    Ok(())
}
fn state_getvalue(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        io.fire_output(host, e, "OnKeyNotFound", None, None);
        return Ok(());
    }
    let key = py_strip(p).to_string();
    let v = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .get_value(&key)
        .cloned();
    match v.or_else(|| state_live(io, host, &key)) {
        None => io.fire_output(host, e, "OnKeyNotFound", Some(&key), None),
        Some(v) => io.fire_output(host, e, "OnValueRead", Some(&format_value(&v)), None),
    }
    Ok(())
}
fn state_compare(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let Some((key, op, expected)) = split_comparison(p) else {
        host.log(
            "Error",
            &format!("LogicState.Compare: no operator in '{}'", p),
        );
        return Ok(());
    };
    let (found, result, value) = {
        let s = host.logic_state(e).ok_or_else(no_store)?;
        let expected = StateValue::Str(expected);
        let (found, result) = s.compare(&key, op, &expected);
        let value = s.get_value(&key).cloned();
        let live = if found {
            None
        } else {
            state_live(io, host, &key)
        };
        match live {
            Some(live) => (
                true,
                crate::values::compare(&live, &crate::values::parse(&expected), op),
                Some(live),
            ),
            None => (found, result, value),
        }
    };
    if !found {
        io.fire_output(host, e, "OnKeyNotFound", Some(&key), None);
        return Ok(());
    }
    let payload = format_value(&value.unwrap_or(StateValue::Null));
    state_branch(io, host, e, result, &payload);
    Ok(())
}
fn state_exists(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let key = py_strip(p).to_string();
    let has = host.logic_state(e).ok_or_else(no_store)?.has_key(&key);
    state_branch(io, host, e, has, &key);
    Ok(())
}
fn state_missing(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let key = py_strip(p).to_string();
    let has = host.logic_state(e).ok_or_else(no_store)?.has_key(&key);
    state_branch(io, host, e, !has, &key);
    Ok(())
}
fn state_clearkey(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let key = py_strip(p).to_string();
    if host.logic_state(e).ok_or_else(no_store)?.clear_key(&key) {
        io.fire_output(host, e, "OnValueCleared", Some(&key), None);
        io.fire_output(host, e, "OnKeyCleared", Some(&key), None);
    }
    Ok(())
}
fn state_clearall(_io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _p: &str) -> R {
    host.logic_state(e).ok_or_else(no_store)?.clear_all();
    Ok(())
}
fn state_copyfrom(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    if host
        .logic_state(e)
        .ok_or_else(no_store)?
        .copy_from(py_strip(p))?
    {
        io.fire_output(host, e, "OnValueSet", None, None);
    }
    Ok(())
}
fn state_copyvalue(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let Some((source, dest)) = p.split_once(',') else {
        return Ok(());
    };
    let (mut source, dest) = (py_strip(source).to_string(), py_strip(dest).to_string());
    // (Rust only.) From a LogicDice, unless the store has such a key.
    if source.starts_with(crate::dice::ASKS)
        && !host.logic_state(e).ok_or_else(no_store)?.has_key(&source)
    {
        let Some(value) = crate::dice::asked_by_name(host, &source) else {
            io.fire_output(host, e, "OnKeyNotFound", Some(&source), None);
            return Ok(());
        };
        let mut s = host.logic_state(e).ok_or_else(no_store)?;
        let w = s.apply_value(&dest, &value, None).checked()?;
        report_state_write(io, host, e, &dest, &w);
        return Ok(());
    }
    let mut store: Option<String> = None;
    if let Some((s, k)) = source.clone().split_once('.') {
        store = Some(py_strip(s).to_string());
        source = py_strip(k).to_string();
    }
    let w = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .copy_value(&source, &dest, store.as_deref())
        .checked()?;
    if !w.ok {
        io.fire_output(host, e, "OnKeyNotFound", Some(&source), None);
        return Ok(());
    }
    report_state_write(io, host, e, &dest, &w);
    Ok(())
}
fn state_arith(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
    p: &str,
    op: &str,
    default: i64,
) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let (key, operand) = state_operand(p);
    let n = match operand {
        Some(t) => values::to_number(&StateValue::Str(t), Num::Int(0)),
        None => Num::Int(default),
    };
    let w = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .arithmetic(&key, op, n)
        .checked()?;
    report_state_write(io, host, e, &key, &w);
    Ok(())
}
fn state_increment(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    state_arith(io, host, e, p, "add", 1)
}
fn state_subtract(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    state_arith(io, host, e, p, "subtract", 1)
}
fn state_multiply(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    state_arith(io, host, e, p, "multiply", 1)
}
fn state_divide(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    state_arith(io, host, e, p, "divide", 1)
}
fn state_min(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    state_arith(io, host, e, p, "min", 0)
}
fn state_max(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    state_arith(io, host, e, p, "max", 0)
}
fn state_decrement(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let (key, operand) = state_operand(p);
    // to_number(operand, 1): non-numeric text subtracts one.
    let n = match operand {
        Some(t) => values::to_number(&StateValue::Str(t), Num::Int(1)),
        None => Num::Int(1),
    };
    let w = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .arithmetic(&key, "subtract", n)
        .checked()?;
    report_state_write(io, host, e, &key, &w);
    Ok(())
}
fn state_clamp(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let parts: Vec<String> = if p.is_empty() {
        Vec::new()
    } else {
        p.split(',').map(|s| py_strip(s).to_string()).collect()
    };
    if parts.len() < 3 {
        return Ok(());
    }
    let w = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .clamp(
            &parts[0],
            &StateValue::Str(parts[1].clone()),
            &StateValue::Str(parts[2].clone()),
        )
        .checked()?;
    report_state_write(io, host, e, &parts[0], &w);
    Ok(())
}
fn state_toggle(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let key = py_strip(p).to_string();
    let w = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .toggle(&key)
        .checked()?;
    report_state_write(io, host, e, &key, &w);
    Ok(())
}
/// `_state_source_id(logic)`: the activator, else the immediate source.
fn state_source_id(io: &IoManager) -> String {
    if !io.current_activator_id().is_empty() {
        io.current_activator_id().to_string()
    } else {
        io.current_source_id().to_string()
    }
}
fn state_set_object_value(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if p.is_empty() {
        return Ok(());
    }
    let sid = state_source_id(io);
    if sid.is_empty() {
        host.log(
            "Error",
            "LogicState.SetObjectValue: no firing entity to key on",
        );
        return Ok(());
    }
    let (key, value) = state_pair(p);
    let (key, vt) = split_typed_key(&key);
    let full_key = object_key(&sid, &key);
    if state_unstorable(&value, vt) {
        report_state_write(io, host, e, &full_key, &WriteResult::refused());
        return Ok(());
    }
    let w = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .set_object_value(&sid, &key, &StateValue::Str(value), vt)
        .checked()?;
    report_state_write(io, host, e, &full_key, &w);
    Ok(())
}
fn state_get_object_value(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let sid = state_source_id(io);
    if p.is_empty() || sid.is_empty() {
        io.fire_output(host, e, "OnKeyNotFound", None, None);
        return Ok(());
    }
    let key = object_key(&sid, py_strip(p));
    let v = host
        .logic_state(e)
        .ok_or_else(no_store)?
        .get_value(&key)
        .cloned();
    match v {
        None => io.fire_output(host, e, "OnKeyNotFound", Some(&key), None),
        Some(v) => io.fire_output(host, e, "OnValueRead", Some(&format_value(&v)), None),
    }
    Ok(())
}
fn state_clear_object_state(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
    _p: &str,
) -> R {
    let sid = state_source_id(io);
    if sid.is_empty() {
        return Ok(());
    }
    if host
        .logic_state(e)
        .ok_or_else(no_store)?
        .clear_object_state(&sid)
        > 0
    {
        io.fire_output(host, e, "OnValueCleared", Some(&sid), None);
        io.fire_output(host, e, "OnKeyCleared", Some(&sid), None);
    }
    Ok(())
}

/// `_STATE_INPUTS`.
const STATE_INPUTS: &[(&str, NativeHandler)] = &[
    ("setvalue", state_setvalue),
    ("getvalue", state_getvalue),
    ("compare", state_compare),
    ("testvalue", state_compare),
    ("exists", state_exists),
    ("missing", state_missing),
    ("clearkey", state_clearkey),
    ("clearall", state_clearall),
    ("copyfrom", state_copyfrom),
    ("copyvalue", state_copyvalue),
    ("increment", state_increment),
    ("add", state_increment),
    ("decrement", state_decrement),
    ("subtract", state_subtract),
    ("multiply", state_multiply),
    ("divide", state_divide),
    ("min", state_min),
    ("max", state_max),
    ("clamp", state_clamp),
    ("toggle", state_toggle),
    ("setobjectvalue", state_set_object_value),
    ("getobjectvalue", state_get_object_value),
    ("clearobjectstate", state_clear_object_state),
];
