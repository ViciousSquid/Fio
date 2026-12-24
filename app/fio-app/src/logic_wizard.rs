//! The Logic Wizard's ready-made scenarios (`editor/logic_wizard.py`): what
//! each is called, the entities it needs and the connections it makes, and
//! how it makes an entity the map does not have. `logic_wizard_ui.rs` is
//! the wizard itself.

use crate::logic_graph::{io_type_of, name_of};
use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

/// `source.output -> target.input`, source and target being roles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WireSpec {
    pub source: &'static str,
    pub output: &'static str,
    pub target: &'static str,
    pub input: &'static str,
}

/// An entity the scenario needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Role {
    pub id: &'static str,
    /// The I/O type it must have.
    pub kind: &'static str,
    pub desc: &'static str,
    /// Where one made by the wizard goes.
    pub pos: Option<[i64; 3]>,
}

/// A scenario's own fire-once choice, in place of the one for all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Once {
    pub label: &'static str,
    pub default: bool,
    pub help: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scenario {
    pub id: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub short: &'static str,
    pub desc: &'static str,
    pub wiring: &'static [WireSpec],
    pub roles: &'static [Role],
    pub once: Option<Once>,
}

const fn wire(source: &'static str, output: &'static str, target: &'static str, input: &'static str) -> WireSpec {
    WireSpec { source, output, target, input }
}

const fn role(id: &'static str, kind: &'static str, desc: &'static str, pos: Option<[i64; 3]>) -> Role {
    Role { id, kind, desc, pos }
}

/// `_names_of_type`: the named objects a role of this type may be, the
/// entities first.
pub fn candidates(w: &World, kind: &str) -> Vec<(ObjectRef, String)> {
    let things = (0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)));
    let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
    things
        .chain(brushes)
        .filter_map(|o| {
            let name = name_of(w, o);
            if name.is_empty() {
                return None;
            }
            let t = io_type_of(w, o);
            (t == kind || t.replace('_', "") == kind).then_some((o, name))
        })
        .collect()
}

/// How the wizard makes something of an I/O type (`_TYPE_FACTORIES`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Factory {
    /// An entity of this class.
    Entity(&'static str),
    Brush,
}

pub fn factory(kind: &str) -> Option<Factory> {
    Some(match kind {
        "light" => Factory::Entity("Light"),
        "speaker" => Factory::Entity("Speaker"),
        "monster" => Factory::Entity("Monster"),
        "prop" => Factory::Entity("Prop"),
        "logic_relay" => Factory::Entity("LogicRelay"),
        "logic_gate" => Factory::Entity("LogicGate"),
        "logic_timer" => Factory::Entity("LogicTimer"),
        "playerstart" => Factory::Entity("PlayerStart"),
        "levelchanger" => Factory::Entity("LevelChanger"),
        "door" | "mover" | "trigger" | "brush" => Factory::Brush,
        _ => return None,
    })
}

/// Where the `n`th thing the wizard makes goes (`_create_entity`).
pub fn position(role: &Role, n: usize) -> Value {
    match role.pos {
        Some(p) => Value::Array(p.iter().map(|&v| Value::Int(v)).collect()),
        None => Value::vec3([n as f64 * 128.0, 0.0, 0.0]),
    }
}

/// The brush `_create_entity` makes for a role of this type.
pub fn brush_record(kind: &str, id: &str, name: &str, pos: Value) -> Map {
    let size = match kind {
        "door" => [96.0, 192.0, 16.0],
        "trigger" | "mover" => [128.0, 16.0, 128.0],
        _ => [64.0; 3],
    };
    let mut b = Map::new();
    b.insert("id", Value::Str(id.into()));
    b.insert("name", Value::Str(name.into()));
    b.insert("pos", pos);
    b.insert("size", Value::vec3(size));
    if kind != "brush" {
        b.insert(format!("is_{kind}").as_str(), Value::Bool(true));
    }
    if kind == "door" {
        b.insert("door_direction", Value::Str("up".into()));
        b.insert("door_distance", Value::Float(128.0));
        b.insert("door_speed", Value::Float(64.0));
        b.insert("door_lip", Value::Float(0.0));
    }
    b
}

/// `SCENARIOS`.
#[rustfmt::skip]
pub const SCENARIOS: &[Scenario] = &[
    Scenario {
        id: "locked_room",
        title: "Locked Room",
        icon: "🚪",
        short: "Monster sleeps until a door opens",
        desc: "A monster starts dormant (triggered=True) and only wakes when a door is opened via another trigger or by the player. Great for ambushes behind unlocked doors.",
        wiring: &[
            wire("door", "OnOpen", "monster", "Wake"),
        ],
        roles: &[
            role("door", "door", "The door that unlocks the monster", Some([0, 0, 0])),
            role("monster", "monster", "The monster to wake", Some([0, 0, -256])),
        ],
        once: None,
    },
    Scenario {
        id: "alarm_system",
        title: "Alarm System",
        icon: "🔔",
        short: "Monster spotting the player triggers an alarm sound",
        desc: "When the monster first sees the player it fires OnSeePlayer, which starts a speaker (alarm, music, etc.). A second connection stops the alarm when the monster loses sight.",
        wiring: &[
            wire("monster", "OnSeePlayer", "speaker", "PlaySound"),
            wire("monster", "OnLostPlayer", "speaker", "StopSound"),
        ],
        roles: &[
            role("monster", "monster", "The monster watching for the player", None),
            role("speaker", "speaker", "The speaker / alarm to activate", None),
        ],
        once: None,
    },
    Scenario {
        id: "chain_reaction",
        title: "Chain Reaction",
        icon: "💥",
        short: "Killing one monster wakes another",
        desc: "When the first monster dies (OnDeath) it sends a Wake signal to a second dormant monster.  Chain as many as you like by applying the wizard repeatedly.",
        wiring: &[
            wire("monster_a", "OnDeath", "monster_b", "Wake"),
        ],
        roles: &[
            role("monster_a", "monster", "The monster that triggers on death", Some([0, 0, 0])),
            role("monster_b", "monster", "The monster to wake", Some([0, 0, -256])),
        ],
        once: None,
    },
    Scenario {
        id: "death_trap",
        title: "Death Trap",
        icon: "⚙",
        short: "Monster death opens a door or activates a mover",
        desc: "Killing a monster opens a door (or fires any connected mover). Use this for 'kill the guard to open the vault' moments.",
        wiring: &[
            wire("monster", "OnDeath", "door", "Open"),
        ],
        roles: &[
            role("monster", "monster", "The monster that must be killed", Some([0, 0, -128])),
            role("door", "door", "The door/mover to activate", Some([0, 0, 0])),
        ],
        once: None,
    },
    Scenario {
        id: "kill_lights",
        title: "Kill the Lights",
        icon: "💡",
        short: "Monster spotting player turns off a light",
        desc: "The moment a monster first sees the player it fires OnSeePlayer, triggering a light to turn off.  Pair with an ambient speaker for a jump-scare atmosphere.",
        wiring: &[
            wire("monster", "OnSeePlayer", "light", "TurnOff"),
            wire("monster", "OnLostPlayer", "light", "TurnOn"),
        ],
        roles: &[
            role("monster", "monster", "The monster watching the area", Some([0, 0, 0])),
            role("light", "light", "The light to extinguish", Some([0, 128, 0])),
        ],
        once: None,
    },
    Scenario {
        id: "timed_patrol",
        title: "Timed Patrol",
        icon: "⏱",
        short: "A timer wakes a dormant monster after N seconds",
        desc: "A LogicTimer fires repeatedly (or once) and sends Wake to a monster.  Set the timer interval in Properties to control the delay. Use fire_once on the connection to wake only once.",
        wiring: &[
            wire("timer", "OnTimer", "monster", "Wake"),
        ],
        roles: &[
            role("timer", "logic_timer", "The timer that controls the delay", None),
            role("monster", "monster", "The monster to patrol", None),
        ],
        once: Some(Once { label: "Wake only once", default: true, help: "If checked the connection fires once; otherwise re-wakes every interval." }),
    },
    Scenario {
        id: "ambush_swarm",
        title: "Ambush Swarm",
        icon: "👹",
        short: "A trigger wakes three monsters at once",
        desc: "A single trigger fires OnTrigger and fan-outs to Wake on three dormant monsters simultaneously.  All three rush the player at once.  Remove roles you don't need, or run the wizard again to add more.",
        wiring: &[
            wire("trigger", "OnTrigger", "monster_a", "Wake"),
            wire("trigger", "OnTrigger", "monster_b", "Wake"),
            wire("trigger", "OnTrigger", "monster_c", "Wake"),
        ],
        roles: &[
            role("trigger", "trigger", "The ambush trigger", Some([0, 0, 0])),
            role("monster_a", "monster", "First monster", Some([-128, 0, -256])),
            role("monster_b", "monster", "Second monster", Some([0, 0, -256])),
            role("monster_c", "monster", "Third monster", Some([128, 0, -256])),
        ],
        once: Some(Once { label: "One-shot ambush", default: true, help: "Ambush fires only once." }),
    },
    Scenario {
        id: "button_door",
        title: "Button Door",
        icon: "🔘",
        short: "Stepping on a trigger opens a door",
        desc: "The simplest classic setup: a floor trigger opens a door when the player walks over it.  Optionally the door closes again when the player leaves the trigger.",
        wiring: &[
            wire("trigger", "OnStartTouch", "door", "Open"),
            wire("trigger", "OnEndTouch", "door", "Close"),
        ],
        roles: &[
            role("trigger", "trigger", "The floor trigger / button", Some([0, 0, 0])),
            role("door", "door", "The door to open", Some([0, 0, -128])),
        ],
        once: None,
    },
    Scenario {
        id: "timed_door",
        title: "Timed Door",
        icon: "⏳",
        short: "Door opens, then auto-closes after a delay",
        desc: "A trigger opens a door, then a logic_timer closes it after a configurable number of seconds.  Good for 'get through before it shuts' pressure moments.  Set the timer interval in Properties to control how long the door stays open.",
        wiring: &[
            wire("trigger", "OnTrigger", "door", "Open"),
            wire("trigger", "OnTrigger", "timer", "Enable"),
            wire("timer", "OnTimer", "door", "Close"),
            wire("timer", "OnTimer", "timer", "Disable"),
        ],
        roles: &[
            role("trigger", "trigger", "The trigger that starts it all", Some([0, 0, 0])),
            role("door", "door", "The door that opens and later closes", Some([0, 0, -128])),
            role("timer", "logic_timer", "Timer that controls the close delay", Some([192, 0, 0])),
        ],
        once: None,
    },
    Scenario {
        id: "locked_door_hint",
        title: "Locked Door Hint",
        icon: "🔒",
        short: "Trying a locked door plays a sound hint",
        desc: "When the player uses a locked door, instead of silence a speaker plays a hint sound (rattle, voice line, buzzer). Pair with a key prop elsewhere to unlock it.",
        wiring: &[
            wire("door", "OnLockedUse", "speaker", "PlaySound"),
        ],
        roles: &[
            role("door", "door", "The locked door", Some([0, 0, 0])),
            role("speaker", "speaker", "Speaker that plays the hint", Some([64, 64, 0])),
        ],
        once: None,
    },
    Scenario {
        id: "prop_unlocks_path",
        title: "Prop Unlocks Path",
        icon: "🔑",
        short: "Collecting a prop opens a door or moves a blocker",
        desc: "When the player collects an item (key, collectible, etc.) a door opens or a mover activates, revealing a new path.  A speaker can optionally play a 'path opened' chime.",
        wiring: &[
            wire("prop", "OnCollected", "door", "Open"),
            wire("prop", "OnCollected", "speaker", "PlaySound"),
        ],
        roles: &[
            role("prop", "prop", "The prop item to collect", Some([0, 0, 0])),
            role("door", "door", "The door or mover to activate", Some([0, 0, -384])),
            role("speaker", "speaker", "Optional chime or voice line", Some([64, 64, -384])),
        ],
        once: Some(Once { label: "One-shot", default: true, help: "Connection fires only once (prop can only be collected once anyway)." }),
    },
    Scenario {
        id: "elevator",
        title: "Elevator",
        icon: "🛗",
        short: "Two triggers move a platform up and down",
        desc: "A trigger at the bottom sends the mover to its end position (up), and a trigger at the top sends it back to the start (down).  Use for lifts, platforms, or any two-button mover.",
        wiring: &[
            wire("trigger_bottom", "OnTrigger", "mover", "Open"),
            wire("trigger_top", "OnTrigger", "mover", "Close"),
        ],
        roles: &[
            role("trigger_bottom", "trigger", "Trigger at the bottom (call up)", Some([0, 0, 0])),
            role("trigger_top", "trigger", "Trigger at the top (send down)", Some([0, 256, 0])),
            role("mover", "mover", "The moving platform", Some([0, 64, 0])),
        ],
        once: None,
    },
    Scenario {
        id: "light_switch",
        title: "Light Switch",
        icon: "🔦",
        short: "Trigger toggles a light on and off each activation",
        desc: "Each time the player activates the trigger it sends Toggle to a light, flipping it between on and off.  Simple and reusable — wire multiple lights to the same trigger for a room-wide switch.",
        wiring: &[
            wire("trigger", "OnTrigger", "light", "Toggle"),
        ],
        roles: &[
            role("trigger", "trigger", "The switch / trigger", Some([0, 0, 0])),
            role("light", "light", "The light to toggle", Some([0, 128, -64])),
        ],
        once: None,
    },
    Scenario {
        id: "respawning_prop",
        title: "Respawning Prop",
        icon: "♻",
        short: "Prop respawns after a timer delay",
        desc: "When the player collects the prop it starts a timer.  When the timer fires it respawns the prop and stops itself.  Set the timer's interval in Properties to control the respawn delay (e.g. 10 seconds for health, 30 for ammo).",
        wiring: &[
            wire("prop", "OnCollected", "timer", "Enable"),
            wire("timer", "OnTimer", "prop", "Respawn"),
            wire("timer", "OnTimer", "timer", "Disable"),
        ],
        roles: &[
            role("prop", "prop", "The prop item to respawn", Some([0, 0, 0])),
            role("timer", "logic_timer", "Timer controlling the respawn delay", Some([192, 0, 0])),
        ],
        once: None,
    },
    Scenario {
        id: "flickering_light",
        title: "Flickering Light",
        icon: "✨",
        short: "A timer toggles a light on and off repeatedly",
        desc: "A LogicTimer repeatedly toggles a light, creating a flickering or strobing effect.  Set the timer interval in Properties to control the flicker speed (e.g. 0.3s for fast flicker, 2s for slow pulse).",
        wiring: &[
            wire("timer", "OnTimer", "light", "Toggle"),
        ],
        roles: &[
            role("timer", "logic_timer", "Timer controlling the flicker rate", None),
            role("light", "light", "The light to flicker", None),
        ],
        once: None,
    },
    Scenario {
        id: "ambient_soundscape",
        title: "Ambient Soundscape",
        icon: "🎵",
        short: "Player spawn starts background music/ambience",
        desc: "When the player spawns, one or more speakers start playing ambient audio.  The speaker's own properties control looping and volume.",
        wiring: &[
            wire("spawn", "OnPlayerSpawn", "speaker", "PlaySound"),
        ],
        roles: &[
            role("spawn", "playerstart", "The player start point", None),
            role("speaker", "speaker", "Speaker playing ambient audio", None),
        ],
        once: None,
    },
    Scenario {
        id: "trap_corridor",
        title: "Trap Corridor",
        icon: "🕳",
        short: "Trigger removes floor brush and plays a sound",
        desc: "When the player steps on a trigger the floor beneath them is killed (removed), they fall, and a trap sound plays. The brush must be named so the I/O system can target it.",
        wiring: &[
            wire("trigger", "OnTrigger", "floor", "Kill"),
            wire("trigger", "OnTrigger", "speaker", "PlaySound"),
        ],
        roles: &[
            role("trigger", "trigger", "The trap trigger", Some([0, 0, 0])),
            role("floor", "brush", "The floor brush to remove", Some([0, -64, 0])),
            role("speaker", "speaker", "Sound effect for the trap", Some([128, 64, 0])),
        ],
        once: Some(Once { label: "One-shot trap", default: true, help: "If checked the trap can only fire once." }),
    },
    Scenario {
        id: "scripted_reveal",
        title: "Scripted Reveal",
        icon: "🎭",
        short: "Trigger removes a wall and fades in a light",
        desc: "A trigger disables a brush (making a wall disappear) and fades in a light to reveal a hidden area, secret room, or dramatic vista.  Set the light's FadeIn parameter to control how many seconds the fade takes (e.g. '2.0').",
        wiring: &[
            wire("trigger", "OnTrigger", "wall", "Disable"),
            wire("trigger", "OnTrigger", "light", "FadeIn"),
        ],
        roles: &[
            role("trigger", "trigger", "The reveal trigger", Some([0, 0, 0])),
            role("wall", "brush", "The wall brush to remove", Some([0, 0, -128])),
            role("light", "light", "Light that reveals the hidden area", Some([0, 64, -192])),
        ],
        once: Some(Once { label: "One-shot reveal", default: true, help: "Reveal happens only once." }),
    },
    Scenario {
        id: "timed_hazard",
        title: "Timed Hazard",
        icon: "⚠",
        short: "Timer toggles a mover back and forth in a loop",
        desc: "A LogicTimer repeatedly toggles a mover, creating a looping hazard — crushing ceiling, swinging gate, retracting bridge.  Set the timer interval in Properties to control the cycle speed.",
        wiring: &[
            wire("timer", "OnTimer", "mover", "Toggle"),
        ],
        roles: &[
            role("timer", "logic_timer", "Timer controlling the cycle", Some([192, 0, 0])),
            role("mover", "mover", "The hazard mover", Some([0, 0, 0])),
        ],
        once: None,
    },
    Scenario {
        id: "arena_battle",
        title: "Arena Battle",
        icon: "⚔",
        short: "Trigger locks doors, wakes monsters; last kill opens exit",
        desc: "COMPLEX — 5 connections, 5 roles.\n\nWalking into the arena trigger locks the entrance and wakes two monsters.  Each monster's OnDeath sends Trigger to a logic_gate (set to AND-2).  When both are dead the gate fires and opens the exit door.\n\nSet the logic_gate's 'required_inputs' property to 2.",
        wiring: &[
            wire("trigger", "OnTrigger", "entrance", "Lock"),
            wire("trigger", "OnTrigger", "monster_a", "Wake"),
            wire("trigger", "OnTrigger", "monster_b", "Wake"),
            wire("monster_a", "OnDeath", "gate", "Trigger"),
            wire("monster_b", "OnDeath", "gate", "Trigger"),
            wire("gate", "OnTrigger", "exit", "Open"),
        ],
        roles: &[
            role("trigger", "trigger", "Floor trigger at the arena entrance", Some([0, 0, 0])),
            role("entrance", "door", "The entrance door (locks behind you)", Some([0, 0, 64])),
            role("monster_a", "monster", "First arena monster", Some([-128, 0, -256])),
            role("monster_b", "monster", "Second arena monster", Some([128, 0, -256])),
            role("gate", "logic_gate", "AND gate (set required_inputs=2)", Some([256, 0, -256])),
            role("exit", "door", "The exit door that opens when all are dead", Some([0, 0, -512])),
        ],
        once: Some(Once { label: "One-shot", default: true, help: "Arena encounter fires only once." }),
    },
    Scenario {
        id: "security_system",
        title: "Security System",
        icon: "🚨",
        short: "Trigger kills lights, wakes guard, sounds alarm, locks exit",
        desc: "COMPLEX — 4 connections, 5 roles.\n\nA security trigger (laser tripwire, pressure plate) sets off a full lockdown: lights go out, an alarm speaker starts, a guard monster wakes, and the exit door locks.  Great for stealth-failure punishment.",
        wiring: &[
            wire("trigger", "OnTrigger", "light", "TurnOff"),
            wire("trigger", "OnTrigger", "speaker", "PlaySound"),
            wire("trigger", "OnTrigger", "guard", "Wake"),
            wire("trigger", "OnTrigger", "exit", "Lock"),
        ],
        roles: &[
            role("trigger", "trigger", "The security tripwire / trigger", Some([0, 0, 0])),
            role("light", "light", "Room light to kill", Some([0, 128, -128])),
            role("speaker", "speaker", "Alarm speaker", Some([64, 64, 0])),
            role("guard", "monster", "Guard monster to wake", Some([0, 0, -256])),
            role("exit", "door", "Exit door to lock", Some([0, 0, -384])),
        ],
        once: Some(Once { label: "One-shot alarm", default: true, help: "Security system fires only once." }),
    },
    Scenario {
        id: "puzzle_door_multi_switch",
        title: "Puzzle Door (Multi-Switch)",
        icon: "🧩",
        short: "Two triggers must both be activated to open a door",
        desc: "COMPLEX — 3 connections, 4 roles.\n\nTwo separate triggers each send Trigger to a logic_gate configured as AND-2.  The door only opens when both triggers have been activated.\n\nSet the logic_gate's 'required_inputs' property to 2.  To make it a 3-switch puzzle, run the wizard again adding a third trigger to the same gate and set required_inputs=3.",
        wiring: &[
            wire("trigger_a", "OnTrigger", "gate", "Trigger"),
            wire("trigger_b", "OnTrigger", "gate", "Trigger"),
            wire("gate", "OnTrigger", "door", "Open"),
        ],
        roles: &[
            role("trigger_a", "trigger", "First switch / trigger", Some([-128, 0, 0])),
            role("trigger_b", "trigger", "Second switch / trigger", Some([128, 0, 0])),
            role("gate", "logic_gate", "AND gate (set required_inputs=2)", Some([0, 0, -128])),
            role("door", "door", "The door that opens", Some([0, 0, -256])),
        ],
        once: None,
    },
    Scenario {
        id: "gauntlet_sequence",
        title: "Gauntlet Sequence",
        icon: "🏃",
        short: "Sequential rooms: open door → wake monster → kill → next door",
        desc: "COMPLEX — 4 connections, 4 roles.\n\nA relay starts the sequence by opening door A and waking a monster.  When the monster dies, door B opens.  Chain this wizard multiple times to build a full gauntlet of sequential encounters.\n\nTo start the sequence from a trigger, wire the trigger's OnTrigger → relay's Trigger input manually or with the Button Door scenario first.",
        wiring: &[
            wire("relay", "OnTrigger", "door_a", "Open"),
            wire("relay", "OnTrigger", "monster", "Wake"),
            wire("monster", "OnDeath", "door_b", "Open"),
            wire("monster", "OnDeath", "door_a", "Close"),
        ],
        roles: &[
            role("relay", "logic_relay", "Relay that kicks off this room", Some([192, 0, 128])),
            role("door_a", "door", "Entrance door (opens then closes)", Some([0, 0, 0])),
            role("monster", "monster", "The monster guarding this room", Some([0, 0, -192])),
            role("door_b", "door", "Exit door (opens on kill)", Some([0, 0, -384])),
        ],
        once: Some(Once { label: "One-shot", default: true, help: "Each room in the gauntlet fires only once." }),
    },
    Scenario {
        id: "level_exit_sequence",
        title: "World Exit Sequence",
        icon: "🏁",
        short: "Trigger plays a sound then changes world after a delay",
        desc: "COMPLEX — 2 connections, 3 roles.\n\nWhen the player hits an exit trigger, a speaker plays a transition sound (fanfare, door slam) and after a short delay the world changer fires.  Set the delay on the Options page to control the pause between sound and load (e.g. 1.5 seconds for a fanfare to play out).",
        wiring: &[
            wire("trigger", "OnTrigger", "speaker", "PlaySound"),
            wire("trigger", "OnTrigger", "levelchanger", "ChangeLevel"),
        ],
        roles: &[
            role("trigger", "trigger", "The exit trigger", Some([0, 0, 0])),
            role("speaker", "speaker", "Transition sound effect", Some([64, 64, 0])),
            role("levelchanger", "levelchanger", "The world changer entity", Some([0, 0, -128])),
        ],
        once: None,
    },
    Scenario {
        id: "relay_chain",
        title: "Relay Chain",
        icon: "🔗",
        short: "Relays fire in sequence with delays for scripted events",
        desc: "COMPLEX — 2 connections, 3 roles.\n\nRelay A fires and triggers Relay B, which fires and triggers Relay C.  Set delays on each connection to create timed sequences (e.g. lights turning on one by one, doors opening in order, sounds playing in sequence).\n\nWire each relay's OnTrigger to whatever effect you want at that step — this wizard just builds the chain itself.",
        wiring: &[
            wire("relay_a", "OnTrigger", "relay_b", "Trigger"),
            wire("relay_b", "OnTrigger", "relay_c", "Trigger"),
        ],
        roles: &[
            role("relay_a", "logic_relay", "First relay (start of chain)", Some([0, 0, 0])),
            role("relay_b", "logic_relay", "Second relay", Some([192, 0, 0])),
            role("relay_c", "logic_relay", "Third relay (end of chain)", Some([384, 0, 0])),
        ],
        once: None,
    },
    Scenario {
        id: "disable_on_trigger",
        title: "Disable on Trigger",
        icon: "🚫",
        short: "Trigger fires once then disables its own collision",
        desc: "A trigger fires its OnTrigger output and simultaneously sends Disable to itself, making it non-solid so the player can never re-trigger it.  Stronger than fire_once because the trigger volume itself disappears.\n\nWire the OnTrigger to whatever you want to happen — this wizard just adds the self-disable.",
        wiring: &[
            wire("trigger", "OnTrigger", "trigger", "Disable"),
        ],
        roles: &[
            role("trigger", "trigger", "The self-disabling trigger", None),
        ],
        once: None,
    },
];
