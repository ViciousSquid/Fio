//! The I/O *declaration*: which inputs and outputs each entity type offers
//! (`IO_REGISTRY`, `register_default_io`, `IO_TYPE_ALIASES`, `ABSTRACT_IO`,
//! `audit_io_coverage`).
//!
//! Python keeps this in module globals; here it is an [`IoRegistry`] value
//! (the [`crate::IoManager`] owns one), built by [`IoRegistry::with_defaults`].

use std::collections::{BTreeSet, HashMap};

/// `IODef`: an input or output with its editor metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoDef {
    pub name: String,
    pub description: String,
    /// `""`, `"float"`, `"int"`, `"string"`, `"bool"` or `"color"`.
    pub param_type: String,
}

impl IoDef {
    pub fn new(name: &str, description: &str, param_type: &str) -> Self {
        IoDef {
            name: name.into(),
            description: description.into(),
            param_type: param_type.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IoTypeDefs {
    pub inputs: Vec<IoDef>,
    pub outputs: Vec<IoDef>,
}

/// `IO_TYPE_ALIASES`.
pub const IO_TYPE_ALIASES: &[(&str, &str)] = &[("prop_physics", "prop")];

/// `SOLID_TOOL_TYPES` / `SOLID_TOOL_INPUTS`.
pub const SOLID_TOOL_TYPES: [&str; 2] = ["clip", "nodraw"];
pub const SOLID_TOOL_INPUTS: [&str; 2] = ["hide", "show"];

/// `IOManager.GENERIC_INPUTS`: inputs every entity accepts.
pub const GENERIC_INPUTS: [&str; 8] = [
    "enable",
    "disable",
    "kill",
    "hide",
    "show",
    "togglevisibility",
    "settint",
    "cleartint",
];

pub fn is_generic_input(lower: &str) -> bool {
    GENERIC_INPUTS.contains(&lower)
}

/// `io_type(entity_type)`: itself, or the type it is an alias of.
pub fn io_type(entity_type: &str) -> String {
    let lower = entity_type.to_lowercase();
    for (alias, real) in IO_TYPE_ALIASES {
        if *alias == lower {
            return (*real).to_string();
        }
    }
    entity_type.to_string()
}

/// `IO_REGISTRY` + `ABSTRACT_IO` + the declared-outputs memo.
#[derive(Clone, Debug, Default)]
pub struct IoRegistry {
    /// Insertion ordered, keyed verbatim (lookup is exact-case).
    types: Vec<(String, IoTypeDefs)>,
    /// `ABSTRACT_IO`: `(entity_type, io_name) -> why`.
    pub abstract_io: Vec<((String, String), String)>,
    declared_outputs_cache: HashMap<String, BTreeSet<String>>,
}

impl IoRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry holding `register_default_io()`.
    pub fn with_defaults() -> Self {
        let mut r = Self::new();
        r.register_default_io();
        r
    }

    /// `register_io(entity_type, inputs, outputs)`.
    pub fn register_io(&mut self, entity_type: &str, inputs: Vec<IoDef>, outputs: Vec<IoDef>) {
        let entity_type = io_type(entity_type);
        let defs = IoTypeDefs { inputs, outputs };
        match self.types.iter_mut().find(|(k, _)| *k == entity_type) {
            Some(slot) => slot.1 = defs,
            None => self.types.push((entity_type.clone(), defs)),
        }
        self.declared_outputs_cache.remove(&entity_type);
    }

    /// `IO_REGISTRY.pop(entity_type)`.
    pub fn unregister(&mut self, entity_type: &str) {
        self.types.retain(|(k, _)| k != entity_type);
        self.declared_outputs_cache.remove(entity_type);
    }

    /// The registered type names, in registration order.
    pub fn types(&self) -> impl Iterator<Item = &str> {
        self.types.iter().map(|(k, _)| k.as_str())
    }

    fn defs(&self, entity_type: &str) -> Option<&IoTypeDefs> {
        let t = io_type(entity_type);
        self.types.iter().find(|(k, _)| *k == t).map(|(_, v)| v)
    }

    /// `is_registered_type(entity_type)`.
    pub fn is_registered_type(&self, entity_type: &str) -> bool {
        self.defs(entity_type).is_some()
    }
    pub fn get_inputs(&self, entity_type: &str) -> &[IoDef] {
        self.defs(entity_type)
            .map(|d| d.inputs.as_slice())
            .unwrap_or(&[])
    }
    pub fn get_outputs(&self, entity_type: &str) -> &[IoDef] {
        self.defs(entity_type)
            .map(|d| d.outputs.as_slice())
            .unwrap_or(&[])
    }
    pub fn get_input_names(&self, entity_type: &str) -> Vec<String> {
        self.get_inputs(entity_type)
            .iter()
            .map(|d| d.name.clone())
            .collect()
    }
    pub fn get_output_names(&self, entity_type: &str) -> Vec<String> {
        self.get_outputs(entity_type)
            .iter()
            .map(|d| d.name.clone())
            .collect()
    }

    /// `declared_outputs(entity_type)`: lowercased, memoised.
    pub fn declared_outputs(&mut self, entity_type: &str) -> &BTreeSet<String> {
        let t = io_type(entity_type);
        if !self.declared_outputs_cache.contains_key(&t) {
            let set = self
                .get_outputs(&t)
                .iter()
                .map(|d| d.name.to_lowercase())
                .collect();
            self.declared_outputs_cache.insert(t.clone(), set);
        }
        &self.declared_outputs_cache[&t]
    }

    pub fn is_abstract(&self, entity_type: &str, name: &str) -> bool {
        self.abstract_io
            .iter()
            .any(|((t, n), _)| t == entity_type && n == name)
    }

    /// `entity_inputs(entity)`: the type's inputs, then the entity's own
    /// (from an entity I/O provider) that the type does not already have.
    pub fn entity_inputs(&self, entity_type: &str, own: &[IoDef]) -> Vec<IoDef> {
        merge_defs(self.get_inputs(entity_type), own)
    }
    /// `entity_outputs(entity)`.
    pub fn entity_outputs(&self, entity_type: &str, own: &[IoDef]) -> Vec<IoDef> {
        merge_defs(self.get_outputs(entity_type), own)
    }

    /// `group_input_names(members)` given the members' I/O types.
    pub fn group_input_names<'a>(
        &self,
        member_types: impl IntoIterator<Item = &'a str>,
    ) -> Vec<String> {
        let mut names = Vec::new();
        let mut seen = BTreeSet::new();
        for t in member_types {
            for d in self.get_inputs(t) {
                if seen.insert(d.name.to_lowercase()) {
                    names.push(d.name.clone());
                }
            }
        }
        names
    }

    /// `audit_io_coverage(io_manager)` given the manager's handler keys
    /// (lowercased `(entity_type, input)` pairs).
    pub fn audit_io_coverage<'a>(
        &self,
        handler_keys: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> IoAudit {
        let handlers: BTreeSet<(String, String)> = handler_keys
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let mut declared = BTreeSet::new();
        let mut unimplemented = Vec::new();
        for (entity_type, defs) in &self.types {
            for d in &defs.inputs {
                let key = (entity_type.to_lowercase(), d.name.to_lowercase());
                declared.insert(key.clone());
                if handlers.contains(&key) || is_generic_input(&key.1) {
                    continue;
                }
                if self.is_abstract(entity_type, &d.name) {
                    continue;
                }
                unimplemented.push((entity_type.clone(), d.name.clone()));
            }
        }
        let known: BTreeSet<String> = self.types.iter().map(|(k, _)| k.to_lowercase()).collect();
        let mut undeclared = Vec::new();
        let mut unknown = Vec::new();
        for (t, n) in &handlers {
            if !known.contains(t) {
                unknown.push((t.clone(), n.clone()));
            } else if !declared.contains(&(t.clone(), n.clone())) {
                undeclared.push((t.clone(), n.clone()));
            }
        }
        unimplemented.sort();
        IoAudit {
            unimplemented_inputs: unimplemented,
            undeclared_inputs: undeclared,
            unknown_types: unknown,
        }
    }

    /// `register_default_io()`.
    pub fn register_default_io(&mut self) {
        for (entity_type, inputs, outputs) in DEFAULT_IO {
            let mk = |list: &[(&str, &str, &str)]| {
                list.iter().map(|(n, d, p)| IoDef::new(n, d, p)).collect()
            };
            self.register_io(entity_type, mk(inputs), mk(outputs));
        }
        for (kind, what) in [("clip", "clip brush"), ("nodraw", "nodraw brush")] {
            self.register_io(
                kind,
                vec![
                    IoDef::new(
                        "Hide",
                        &format!("Hide this {what}: it stops being solid"),
                        "",
                    ),
                    IoDef::new("Show", &format!("Show this {what}: it is solid again"), ""),
                ],
                vec![],
            );
        }
        // Keep Python's registration order: clip/nodraw come after decal and
        // before brush.
        let pos_decal = self.types.iter().position(|(k, _)| k == "decal").unwrap();
        let clip = self.types.iter().position(|(k, _)| k == "clip").unwrap();
        let tail: Vec<_> = self.types.drain(clip..).collect();
        for (i, item) in tail.into_iter().enumerate() {
            self.types.insert(pos_decal + 1 + i, item);
        }
    }
}

fn merge_defs(declared: &[IoDef], own: &[IoDef]) -> Vec<IoDef> {
    let seen: BTreeSet<String> = declared.iter().map(|d| d.name.to_lowercase()).collect();
    let mut out = declared.to_vec();
    out.extend(
        own.iter()
            .filter(|d| !seen.contains(&d.name.to_lowercase()))
            .cloned(),
    );
    out
}

/// What [`IoRegistry::audit_io_coverage`] reports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IoAudit {
    pub unimplemented_inputs: Vec<(String, String)>,
    pub undeclared_inputs: Vec<(String, String)>,
    pub unknown_types: Vec<(String, String)>,
}

type Defs = &'static [(&'static str, &'static str, &'static str)];

/// `register_default_io()`, transcribed in registration order (clip and
/// nodraw are added by code, as in the Python loop).
const DEFAULT_IO: &[(&str, Defs, Defs)] = &[
    ("trigger",
     &[
        ("Enable", "Enable this trigger", ""),
        ("Disable", "Disable this trigger", ""),
        ("Toggle", "Toggle enabled state", ""),
        ("TouchTest", "Fire OnTrigger if a filtered activator is inside (a Once trigger that has fired: nothing)", ""),
        ("Reset", "Re-arm a Once trigger that has fired: it may fire once more, on the next entry (a Multiple trigger ignores it)", ""),
        ("Teleport", "Teleport the touching activator to target_node", ""),
        ("SetTargetNode", "Change the target PathNode name", "string"),
        ("Hide", "Hide this trigger", ""),
        ("Show", "Show this trigger", ""),
        ("ToggleVisibility", "Toggle visibility", ""),
        ("SetTint", "Set tint colour (R G B, 0-255)", "color"),
        ("ClearTint", "Remove tint override", ""),
     ],
     &[
        ("OnTrigger", "Fired when activated", ""),
        ("OnStartTouch", "Fired when a filtered activator enters", ""),
        ("OnEndTouch", "Fired when a filtered activator exits", ""),
        ("OnTeleport", "Fired after an activator is teleported", ""),
     ]),
    ("gravity",
     &[
        ("Enable", "Turn the volume on: its gravity applies inside it", ""),
        ("Disable", "Turn the volume off: world gravity inside it", ""),
        ("Toggle", "Turn the volume on if off, off if on", ""),
        ("SetGravity", "The way gravity pulls inside: down, up, north, south, east, west, or an \"x y z\" vector (its nearest axis)", "string"),
        ("FlipGravity", "Reverse the way gravity pulls inside", ""),
        ("SetStrength", "How hard gravity pulls, as a share of the world's: 1 normal, 0 zero-g (inside the volume only)", "float"),
        ("SetBlendTime", "Seconds a change of gravity takes to come in", "float"),
     ],
     &[
        ("OnEnabled", "Fired when the volume is turned on", ""),
        ("OnDisabled", "Fired when the volume is turned off", ""),
        ("OnGravityChanged", "Fired when its direction or strength changes (value: the new direction)", ""),
        ("OnPlayerEnter", "Fired when the player comes under the volume", ""),
        ("OnPlayerLeave", "Fired when the player leaves the volume", ""),
     ]),
    ("section",
     &[
        ("TurnOff", "Park and hide everything in this section (what another section that is on has too stays)", ""),
        ("TurnOn", "Bring everything in this section back, as it was", ""),
        ("Toggle", "Turn the section off if on, on if off", ""),
     ],
     &[
        ("OnTurnedOn", "Fired when the section is turned on", ""),
        ("OnTurnedOff", "Fired when the section is turned off", ""),
     ]),
    ("door",
     &[
        ("Open", "Open the door", ""),
        ("Close", "Close the door", ""),
        ("Toggle", "Toggle open/closed state", ""),
        ("Stop", "Halt the door where it is", ""),
        ("Reverse", "Send the door back the way it came", ""),
        ("Lock", "Lock the door", ""),
        ("Unlock", "Unlock the door", ""),
        ("SetSpeed", "Set movement speed", "float"),
        ("Hide", "Hide this door", ""),
        ("Show", "Show this door", ""),
        ("ToggleVisibility", "Toggle visibility", ""),
        ("SetTint", "Set tint colour (R G B, 0-255)", "color"),
        ("ClearTint", "Remove tint override", ""),
        ("GlowOn", "Start glowing (a brush with the Glow shader)", ""),
        ("GlowOff", "Stop glowing: drawn as an ordinary brush, giving no light", ""),
        ("ToggleGlow", "Switch between glowing and not glowing", ""),
     ],
     &[
        ("OnOpen", "Fired when door starts opening", ""),
        ("OnClose", "Fired when door starts closing", ""),
        ("OnFullyOpen", "Fired when door is fully open", ""),
        ("OnFullyClosed", "Fired when door is fully closed", ""),
        ("OnLockedUse", "Fired when player tries locked door", ""),
     ]),
    ("mover",
     &[
        ("Open", "Move to end position", ""),
        ("Close", "Move to start position", ""),
        ("Toggle", "Toggle movement direction", ""),
        ("Stop", "Halt the mover where it is", ""),
        ("Reverse", "Reverse the direction of travel", ""),
        ("SetPosition", "Set position (0-1)", "float"),
        ("SetSpeed", "Set movement speed", "float"),
        ("Enable", "Enable movement", ""),
        ("Disable", "Disable movement", ""),
        ("FollowPath", "Start following a PathNode chain (param = node name)", "string"),
        ("MoveToPathNode", "Go to a PathNode and stop there, e.g. an elevator floor (param = node name)", "string"),
        ("StopPath", "Stop PathNode following and hold position", ""),
        ("SetPathTarget", "Set PathNode name to follow", "string"),
        ("Hide", "Hide this mover", ""),
        ("Show", "Show this mover", ""),
        ("ToggleVisibility", "Toggle visibility", ""),
        ("SetTint", "Set tint colour (R G B, 0-255)", "color"),
        ("ClearTint", "Remove tint override", ""),
        ("GlowOn", "Start glowing (a brush with the Glow shader)", ""),
        ("GlowOff", "Stop glowing: drawn as an ordinary brush, giving no light", ""),
        ("ToggleGlow", "Switch between glowing and not glowing", ""),
     ],
     &[
        ("OnFullyOpen", "Fired when reaching end position", ""),
        ("OnFullyClosed", "Fired when reaching start position", ""),
        ("OnPathNodeReached", "Fired each time mover arrives at a PathNode", ""),
     ]),
    ("light",
     &[
        ("TurnOn", "Turn light on", ""),
        ("TurnOff", "Turn light off", ""),
        ("Toggle", "Toggle on/off state", ""),
        ("SetBrightness", "Set intensity (0-10)", "float"),
        ("SetColor", "Set colour (R G B)", "color"),
        ("EnableShadows", "Start casting depth cube-map shadows", ""),
        ("DisableShadows", "Stop casting shadows", ""),
        ("ToggleShadows", "Toggle shadow casting on/off", ""),
        ("FadeIn", "Fade in over time", "float"),
        ("FadeOut", "Fade out over time", "float"),
        ("Hide", "Hide this light entity", ""),
        ("Show", "Show this light entity", ""),
        ("ToggleVisibility", "Toggle visibility", ""),
        ("StartPath", "Travel along its path nodes (or carry on from where it paused)", ""),
        ("StopPath", "Pause where it is on its path", ""),
        ("TogglePath", "Travel along its path, or pause", ""),
     ],
     &[
        ("OnPathNodeReached", "Fired at each path node reached (value: the node name)", ""),
        ("OnPathEnd", "Fired when it reaches the end of its path", ""),
        ("OnTurnedOn", "Fired when light turns on", ""),
        ("OnTurnedOff", "Fired when light turns off", ""),
        ("OnShadowsEnabled", "Fired when shadow casting is enabled", ""),
        ("OnShadowsDisabled", "Fired when shadow casting is disabled", ""),
     ]),
    ("speaker",
     &[
        ("PlaySound", "Start playing sound", ""),
        ("StopSound", "Stop playing sound", ""),
        ("Toggle", "Toggle playback", ""),
        ("SetVolume", "Set volume (0-1)", "float"),
        ("Hide", "Hide this speaker entity", ""),
        ("Show", "Show this speaker entity", ""),
        ("ToggleVisibility", "Toggle visibility", ""),
     ],
     &[
        ("OnSoundStarted", "Fired when sound starts", ""),
        ("OnSoundFinished", "Fired when sound ends", ""),
     ]),
    ("prop",
     &[
        ("Enable", "Enable this prop", ""),
        ("Disable", "Disable this prop", ""),
        ("Collect", "Collect this prop", ""),
        ("Respawn", "Respawn this prop", ""),
        ("SetValue", "Set collection value", "int"),
        ("Drop", "Release this prop if it is being carried", ""),
        ("Wake", "Resume physics simulation", ""),
        ("Hide", "Hide this prop", ""),
        ("Show", "Show this prop", ""),
        ("ToggleVisibility", "Toggle this prop between hidden and shown", ""),
        ("Explode", "Blow up this prop now, if it is Explosive", ""),
        ("Damage", "Damage this prop (param: amount); an Explosive prop explodes once it has taken its Health", "int"),
        ("StartRotate", "Start this model rotating (its Animation tab: Rotate); a Turn model turns to its Angle", ""),
        ("StopRotate", "Stop rotating: Continuous coasts down, Swing eases to rest, Turn turns back", ""),
        ("ToggleRotate", "Start this model rotating, or stop it", ""),
        ("ReverseRotate", "Rotate the other way (a Turn model turns back, or on again)", ""),
        ("SetRotateSpeed", "Set the rotate speed for this Play, degrees a second (Continuous: negative is the other way)", "float"),
        ("Reset", "Put this prop back where Play began, as it stood", ""),
     ],
     &[
        ("OnCarried", "Fired when the player carries this prop", ""),
        ("OnDropped", "Fired when the player drops this prop", ""),
        ("OnRest", "Fired when this prop comes to rest", ""),
        ("OnCollected", "Fired when the player collects this prop", ""),
        ("OnRespawn", "Fired when this prop respawns", ""),
        ("OnBurn", "Fired when this Explosive prop catches fire (it has a Burn time, and its health is gone)", ""),
        ("OnExplode", "Fired when this Explosive prop explodes", ""),
        ("OnRotateStarted", "Fired when this model starts rotating", ""),
        ("OnRotateStopped", "Fired when this model comes to rest (a Turn model: at either end)", ""),
        ("OnRotateBeat", "Fired at each of its Beats per turn (a fan's blades passing, a wheel's joints), in step with the model", ""),
        ("OnPutAway", "Fired when this prop is put into a receptacle", ""),
     ]),
    ("logic_relay",
     &[
        ("Trigger", "Fire the OnTrigger output", ""),
        ("Enable", "Enable this relay", ""),
        ("Disable", "Disable this relay", ""),
        ("Toggle", "Toggle enabled state", ""),
        ("Reset", "Re-arm a fire_once relay so it can fire again", ""),
        ("CancelPending", "Cancel any pending triggers", ""),
     ],
     &[
        ("OnTrigger", "Fired when triggered", ""),
     ]),
    ("logic_timer",
     &[
        ("Enable", "Start the timer", ""),
        ("Disable", "Stop the timer", ""),
        ("Toggle", "Toggle timer state", ""),
        ("FireTimer", "Fire immediately", ""),
        ("Start", "Start the timer (same as Enable)", ""),
        ("Stop", "Stop the timer (same as Disable)", ""),
        ("SetTime", "Set interval in seconds", "float"),
        ("ResetTimer", "Reset to initial time", ""),
        ("SetScreenText", "Set the line shown beside it on screen", "string"),
        ("ShowOnScreen", "Show it on screen (fades in)", ""),
        ("HideOnScreen", "Hide it from the screen (fades out)", ""),
        ("ToggleOnScreen", "Show or hide it on screen", ""),
     ],
     &[
        ("OnTimer", "Fired when timer elapses", ""),
        ("OnFinished", "Fired when a one-shot timer stops itself", ""),
     ]),
    ("playerstart",
     &[],
     &[
        ("OnPlayerSpawn", "Fired when player spawns here", ""),
        ("OnPlayerDeath", "Fired when the player dies; {value} in the parameter is who did it: a UUID, !player, or empty", ""),
        ("OnKeyDown", "Primary start: fired when a player presses one of its Game keys (value: the key's name)", ""),
        ("OnKeyUp", "Primary start: fired when a player lets go of one of its Game keys (value: the key's name)", ""),
     ]),
    ("monster",
     &[
        ("Enable", "Enable AI", ""),
        ("Disable", "Disable AI", ""),
        ("Kill", "Kill this monster", ""),
        ("SetTarget", "Set pursuit target (entity name, blank = player)", "string"),
        ("Wake", "Wake from dormant state", ""),
        ("Sleep", "Return to dormant state", ""),
        ("SetHealth", "Set current health", "int"),
        ("GiveHealth", "Heal by this much, up to the health it began with", "int"),
        ("GiveAmmo", "Give shots to one with Limited ammo, up to what it began with", "int"),
        ("GiveItem", "Put an item in its inventory: a name, or a name and how many (gold 5)", "string"),
        ("TakeItem", "Take an item from its inventory, if it has that many (gold 5)", "string"),
        ("CheckItem", "Ask whether it has an item, or that many (gold 5)", "string"),
        ("Respawn", "Revive at full health (param overrides the health)", "int"),
        ("Hide", "Hide this monster", ""),
        ("Show", "Show this monster", ""),
        ("ToggleVisibility", "Toggle visibility", ""),
     ],
     &[
        ("OnDeath", "Fired when killed; {value} in the parameter is who did it: a UUID, !player, or empty", ""),
        ("OnDamaged", "Fired when taking damage; {value} in the parameter is who did it: a UUID, !player, or empty", ""),
        ("OnSeePlayer", "Fired on first sight of the player", ""),
        ("OnLostPlayer", "Fired when player leaves sight range", ""),
        ("OnAttack", "Fired each time the monster attacks", ""),
        ("OnRespawn", "Fired when revived by the Respawn input", ""),
        ("OnPickup", "Fired when it takes a pickup (value: the health or ammo it has now, or the item's name)", ""),
        ("OnLowAmmo", "Limited ammo: fired when a quarter of its shots are left", ""),
        ("OnOutOfAmmo", "Limited ammo: fired when it has no shots left", ""),
        ("OnItemGiven", "Fired when GiveItem puts an item in its inventory (value: its name)", ""),
        ("OnItemTaken", "Fired when TakeItem takes an item (value: its name)", ""),
        ("OnHasItem", "Fired by CheckItem when it has the item (value: its name)", ""),
        ("OnItemMissing", "Fired by TakeItem or CheckItem when it has too few (value: the item's name)", ""),
     ]),
    ("decal",
     &[
        ("SetText", "Paint these words on the decal (\\n: new line)", "string"),
        ("ClearText", "Remove the words", ""),
        ("SetFont", "Draw the words in this font (by name, e.g. Fio UI)", "string"),
        ("SetTextColor", "Make the words Black or White", "string"),
        ("SetTint", "Tint the decal: r g b (0-255) or #rrggbb; white for none", "string"),
        ("Hide", "Hide this decal", ""),
        ("Show", "Show this decal", ""),
        ("ToggleVisibility", "Toggle visibility", ""),
     ],
     &[]),
    ("brush",
     &[
        ("Enable", "Enable (make solid)", ""),
        ("Disable", "Disable (make non-solid)", ""),
        ("Toggle", "Toggle solid state", ""),
        ("Kill", "Remove from world", ""),
        ("Hide", "Hide this brush", ""),
        ("Show", "Show this brush", ""),
        ("ToggleVisibility", "Toggle visibility", ""),
        ("SetTint", "Set tint colour (R G B, 0-255)", "color"),
        ("ClearTint", "Remove tint override", ""),
        ("GlowOn", "Start glowing (a brush with the Glow shader)", ""),
        ("GlowOff", "Stop glowing: drawn as an ordinary brush, giving no light", ""),
        ("ToggleGlow", "Switch between glowing and not glowing", ""),
     ],
     &[]),
    ("logic_gate",
     &[
        ("Trigger", "Assert one input signal (param: its name; blank means \"anonymous\")", "string"),
        ("ClearInput", "De-assert one input signal (param: its name)", "string"),
        ("ToggleInput", "Flip one input signal between asserted and not", "string"),
        ("Reset", "De-assert every input signal", ""),
        ("Evaluate", "Re-test the gate without changing any input", ""),
        ("Enable", "Enable gate", ""),
        ("Disable", "Disable gate", ""),
        ("Toggle", "Toggle enabled state", ""),
     ],
     &[
        ("OnTrigger", "Fired when the gate condition is met", ""),
        ("OnFalse", "Fired when the gate is evaluated and the condition fails", ""),
     ]),
    ("levelchanger",
     &[
        ("Trigger", "Trigger world change", ""),
        ("ChangeLevel", "Change to the target map (optional parameter overrides map name)", ""),
     ],
     &[
        ("OnUse", "Fired when the player uses this world changer", ""),
     ]),
    ("path_node",
     &[
        ("Enable", "Allow monsters to patrol to this node", ""),
        ("Disable", "Prevent monsters from patrolling to this node", ""),
        ("Toggle", "Toggle whether this node accepts patrolling monsters", ""),
     ],
     &[
        ("OnMonsterArrived", "Fires when a patrolling monster enters this node's radius", ""),
        ("OnMonsterLeft", "Fires when a patrolling monster leaves this node's radius", ""),
        ("OnWaitStart", "Fires when a monster begins waiting at this node", ""),
        ("OnWaitEnd", "Fires when a monster finishes waiting and advances to next node", ""),
        ("OnCameraArrived", "Fires when a LogicCamera arrives at this node", ""),
        ("OnMoverArrived", "Fires when a mover reaches this node (value: the mover's name)", ""),
     ]),
    ("logic_camera",
     &[
        ("Start", "Begin the cinematic camera sequence", ""),
        ("Stop", "Abort and return camera to the player", ""),
        ("Pause", "Freeze camera at current chain position", ""),
        ("Resume", "Continue a paused sequence", ""),
        ("SetSpeed", "Override travel speed", "float"),
        ("LookAt", "Smoothly face an entity by name or UUID", "string"),
        ("ShowView", "Show what this camera sees while the game goes on (value: for how many seconds, e.g. 5; blank: until EndView)", "float"),
        ("EndView", "Give the view back to the player", ""),
     ],
     &[
        ("OnStart", "Fired when sequence begins", ""),
        ("OnReachNode", "Fired each time the camera arrives at a PathNode", ""),
        ("OnFinished", "Fired when the camera reaches the last node", ""),
     ]),
    ("logic_command",
     &[
        ("RunCommand", "Run a console command (param: the command line, e.g. \"cam 2\"); blank uses the command property", "string"),
        ("Trigger", "Run a console command (alias of RunCommand, so a generic trigger chain can drive one)", "string"),
        ("SetCommand", "Set the default command string", "string"),
        ("Enable", "Allow this entity to run commands", ""),
        ("Disable", "Prevent this entity from running commands", ""),
     ],
     &[
        ("OnCommand", "Fired after a command is queued (param: the command line)", ""),
     ]),
    ("effect",
     &[
        ("SetType", "Set the Effect TYPE (FIRE, ORB, EXPLOSION, CUSTOM, or PARTICLES)", "string"),
        ("SetFireTexture", "Select FIRE variant number 1-5", "string"),
        ("SetOrbTexture", "Select ORB variant number 1-5", "string"),
        ("SetCustomGif", "Set the CUSTOM GIF path", "string"),
        ("SetLoop", "Set whether a CUSTOM GIF loops", "bool"),
        ("SetEmitter", "Set the particle emitter (NONE, SMOKE, STEAM, SPARKS, SPLASH, MIST, or DUST)", "string"),
        ("Hide", "Hide this Effect", ""),
        ("Show", "Show this Effect", ""),
        ("ToggleVisibility", "Toggle Effect visibility", ""),
        ("Explode", "Play its explosion once; a FIRE (or other type) burns again afterwards unless Return after exploding is off", ""),
     ],
     &[
        ("OnChanged", "Fired when an authored Effect control changes (parameter: value)", "string"),
        ("OnExplode", "Fired when it explodes", ""),
        ("OnExplodeFinished", "Fired when its explosion has played (a returning Effect is its own type again)", ""),
     ]),
    ("portal",
     &[
        ("Enable", "Activate the portal (renders and teleports)", ""),
        ("Disable", "Deactivate the portal", ""),
        ("Toggle", "Toggle active state", ""),
        ("SetColor", "Set rim/glow colour (R G B, 0-255)", "color"),
        ("SetTarget", "Change the paired portal target name", "string"),
        ("ShowRim", "Show the rim glow border", ""),
        ("HideRim", "Hide the rim glow border", ""),
        ("RimLightOn", "The rim gives light in its colour", ""),
        ("RimLightOff", "The rim gives no light", ""),
        ("LightThroughOn", "The other side's light comes through", ""),
        ("LightThroughOff", "No light comes through", ""),
        ("DoorOfLightOn", "From afar it is nothing but light in its colour", ""),
        ("DoorOfLightOff", "One sees through from afar as well", ""),
        ("SetWidth", "Set portal width in units", "float"),
        ("SetHeight", "Set portal height in units", "float"),
     ],
     &[
        ("OnEnabled", "Fired when portal is activated", ""),
        ("OnDisabled", "Fired when portal is deactivated", ""),
        ("OnToggled", "Fired when portal is toggled", ""),
        ("OnTeleport", "Fired when an entity passes through", ""),
        ("OnPlayerEnter", "Fired once per transit when the player passes through", ""),
     ]),
    ("logic_spawner",
     &[
        ("Spawn", "Spawn one entity at the target PathNode", ""),
        ("Enable", "Allow spawning", ""),
        ("Disable", "Prevent spawning", ""),
        ("SetTargetNode", "Change spawn location: a PathNode, any other object by name or UUID, or !activator", "string"),
        ("Toggle", "Allow spawning if prevented, prevent it if allowed", ""),
        ("SetSpawnType", "Spawn this kind of entity from now on (param: an entity class, e.g. Monster, Prop; a GUI list row passes its text)", "string"),
        ("SetSpawnCount", "Entities made by each Spawn (param: a number)", "int"),
        ("SetMaxSpawn", "The most it will ever make (param: a number; 0 for no limit)", "int"),
        ("ResetCount", "Forget how many it has made, so max_spawn counts from 0 again", ""),
     ],
     &[
        ("OnSpawn", "Fired each time an entity is spawned; {value} in the parameter is its UUID", ""),
        ("OnMaxReached", "Fired when max_spawn limit is hit", ""),
     ]),
    ("shake",
     &[
        ("Shake", "Shake the screen (param: intensity 0-1, else its own)", "string"),
        ("Stop", "Stop every shake now", ""),
     ],
     &[
        ("OnShake", "Fired each time it shakes the screen", ""),
     ]),
    ("logic_state",
     &[
        ("SetValue", "Set a value (param: \"key=value\", or \"key:type=value\" to state the type outright)", "string"),
        ("GetValue", "Read a key and fire OnValueRead (param: key name, or dice:NAME for a LogicDice's last result)", "string"),
        ("ClearKey", "Remove a single key (param: key name)", "string"),
        ("ClearAll", "Remove all keys", ""),
        ("CopyFrom", "Copy all keys from another store by name", "string"),
        ("CopyValue", "Copy one key to another (param: \"from,to\" or \"store.from,to\"), or a LogicDice's result (\"dice:NAME,to\", or \"dice:NAME:WHAT,to\" with what GetResult is asked)", "string"),
        ("Increment", "Add to a numeric value (param: \"key,amount\"; amount defaults to 1)", "string"),
        ("Decrement", "Subtract from a numeric value (param: \"key,amount\")", "string"),
        ("Add", "Add to a numeric value (param: \"key,amount\")", "string"),
        ("Subtract", "Subtract from a numeric value (param: \"key,amount\")", "string"),
        ("Multiply", "Multiply a numeric value (param: \"key,factor\")", "string"),
        ("Divide", "Divide a numeric value (param: \"key,divisor\")", "string"),
        ("Min", "Keep the smaller of the value and the operand (param: \"key,value\")", "string"),
        ("Max", "Keep the larger of the value and the operand (param: \"key,value\")", "string"),
        ("Clamp", "Confine a value to a range (param: \"key,low,high\")", "string"),
        ("Toggle", "Invert a value as a boolean (param: key name)", "string"),
        ("Compare", "Test a key and fire OnTrue/OnFalse (param: \"key>=value\"; also == != > < <=)", "string"),
        ("Exists", "Fire OnTrue if a key is present, OnFalse if not (param: key name)", "string"),
        ("Missing", "Fire OnTrue if a key is absent, OnFalse if present (param: key name)", "string"),
        ("TestValue", "Compare a key against a value (legacy name for Compare)", "string"),
        ("SetObjectValue", "Set a value against the firing entity's UUID (param: \"key=value\")", "string"),
        ("GetObjectValue", "Read a value held against the firing entity's UUID (param: key name)", "string"),
        ("ClearObjectState", "Forget every value held against the firing entity's UUID", ""),
     ],
     &[
        ("OnValueSet", "Fired for every accepted write (param: \"key=value\")", ""),
        ("OnValueChanged", "Fired only when a write actually changed the value (param: \"key=value\")", ""),
        ("OnValueRead", "Fired by GetValue (param: the value)", ""),
        ("OnValueCleared", "Fired when a key is removed (param: key name)", ""),
        ("OnKeyCleared", "Legacy name for OnValueCleared (param: key name)", ""),
        ("OnStoreFull", "Fired when a new key would exceed the store capacity", ""),
        ("OnKeyNotFound", "Fired when a read or comparison targets a missing key", ""),
        ("OnTrue", "Fired when a Compare/Exists/Missing test passes (param: the value)", ""),
        ("OnFalse", "Fired when a Compare/Exists/Missing test fails (param: the value)", ""),
        ("OnCompareTrue", "Legacy name for OnTrue (param: the value)", ""),
        ("OnCompareFalse", "Legacy name for OnFalse (param: the value)", ""),
     ]),
    ("receptacle",
     &[
        ("Reset", "Empty the receptacle; send its objects home", ""),
        ("Enable", "Allow objects to be placed here", ""),
        ("Disable", "Refuse new objects", ""),
     ],
     &[
        ("OnObjectPlaced", "Fired each time an object is stowed here; {value} in the parameter is how many are inside", "int"),
        ("OnFull", "Fired when the receptacle reaches capacity", ""),
     ]),
    ("goal",
     &[
        ("Add", "Count this many more (none given: 1)", "int"),
        ("Subtract", "Count this many fewer (none given: 1)", "int"),
        ("SetCount", "Make the count this", "int"),
        ("SetTarget", "Change how many are needed: a number, or all", "string"),
        ("Reset", "Back to nothing counted; it can be reached again", ""),
        ("Enable", "Count, and show on the screen if it is set to", ""),
        ("Disable", "Stop counting, and leave the screen", ""),
     ],
     &[
        ("OnProgress", "Fired when the count changes; {value} in the parameter is 'done/needed'", "string"),
        ("OnComplete", "Fired once when the target is reached", ""),
     ]),
    ("logic_dice",
     &[
        ("Roll", "Roll the dice (param: nothing for its own, or for this once others such as 2d6+3, a target after them: 1d20 14, advantage or disadvantage, and any of: times 3, for WORDS, seed 7, silent, console, window, view, window GUI, scale 2, size 400x200, speed 2, hold 5)", "string"),
        ("Check", "Roll a d20 that succeeds this often (param: 0 to 1, or 35%)", "string"),
        ("RandomNumber", "Ask for a random number (param: low,high)", "string"),
        ("Odds", "Ask how likely the target is, 0 to 1, without a roll (param: nothing, a target, or dice,target)", "string"),
        ("GetResult", "Ask for an earlier result (param: nothing for the last, 2 to 50 for one further back, or highest, lowest, sum, average, count)", "string"),
        ("ClearResults", "Forget the results so far", ""),
        ("SetDice", "Change its dice (param: such as 2d6+3)", "string"),
        ("SetTarget", "Change what a roll must reach; empty for nothing", "string"),
        ("SetSeed", "Begin its random numbers at this seed; empty for the map's", "string"),
        ("Enable", "Allow it to be rolled", ""),
        ("Disable", "Ignore Roll, Check and RandomNumber", ""),
     ],
     &[
        ("OnRoll", "Fired at each roll; {value} in the parameter is the total", "int"),
        ("OnSuccess", "Fired when a roll reaches the target; {value} in the parameter is the total", "int"),
        ("OnFailure", "Fired when a roll falls short of the target; {value} in the parameter is the total", "int"),
        ("OnResult", "Fired with the answer to RandomNumber, Odds and GetResult; {value} in the parameter is the number", "float"),
        ("OnNoResult", "Fired when GetResult asks for one there is not", ""),
     ]),
    ("logic_swap",
     &[
        ("Swap", "Give its targets a look, picked by chance", ""),
        ("SwapTo", "Give them this look, whatever its chance or condition (param: its name, or its number from 1)", "string"),
        ("Next", "Give them the look after the one they have", ""),
        ("Restore", "Make them as they were made", ""),
        ("Enable", "Allow it to swap", ""),
        ("Disable", "Ignore Swap, SwapTo and Next", ""),
     ],
     &[
        ("OnSwapped", "Fired when its targets have been given a look; {value} in the parameter is the look's name, if all have the same", "string"),
     ]),
];
