> Applies to Fio 4.0.

# Logic Entities

<img width="45" height="45" alt="LogicRelay" title="LogicRelay" src="https://github.com/user-attachments/assets/5e794714-b5f9-4a05-a3a8-0af16e819a10" />
<img width="45" height="45" alt="LogicGate" title="LogicGate" src="https://github.com/user-attachments/assets/8ceb4c08-1524-4d53-95cc-5245ce3270df" />
<img width="45" height="45" alt="LogicTimer" title="LogicTimer" src="https://github.com/user-attachments/assets/49fd7ffe-a11a-4edd-bc8e-d58bb1aa591d" />
<img width="45" height="45" alt="LogicCommand" title="LogicCommand" src="https://github.com/user-attachments/assets/4e08659a-720d-40af-a127-483dec2171dc" />
<img width="45" height="45" alt="LogicCamera" title="LogicCamera" src="https://github.com/user-attachments/assets/c1462757-f244-4df0-a6ab-fe2e1abf2b9b" />
<img width="45" height="45" alt="Camera" title="Spawner" src="https://github.com/user-attachments/assets/ba2fec59-e3cb-421e-9632-9fa09e568323" />
<img width="45" height="45" alt="LogicState" title="LogicState" src="https://github.com/user-attachments/assets/fec15fb9-afa8-4b7b-8bd2-b3bf3e7e723f" />
<img width="45" height="45" alt="LogicDice" title="LogicDice" src="https://raw.githubusercontent.com/ViciousSquid/Fio/4.0-RUST-REWRITE/assets/sprites/logic_dice.png" />

**Logic entities** are Things with no presence in the game world. They exist only as nodes in the [I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System): they receive inputs, hold a little state, and fire outputs. None of them is evaluated per frame except the timer's countdown; everything else happens because a connection delivered an input.

| Entity | Class | `type` in the map | Purpose | Reference |
| :--- | :--- | :--- | :--- | :--- |
| LogicRelay | `LogicRelay` | `logic_relay` | Pass an event on, gated by enabled / fire-once | this page |
| LogicGate | `LogicGate` | `logic_gate` | Combine several signals with AND / OR / XOR / NAND / NOR | this page |
| LogicTimer | `LogicTimer` | `logic_timer` | Fire after an interval, once or repeatedly | [LogicTimer](https://github.com/ViciousSquid/Fio/wiki/LogicTimer) |
| LogicCommand | `LogicCommand` | `logic_command` | Run a console command | [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) |
| LogicState | `LogicState` | `logic_state` | Typed, persistent key/value state | [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) |
| LogicDice | `LogicDice` | `logic_dice` | *New in 4.0.* Roll dice, random numbers, odds | [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) |
| LogicCamera | `LogicCamera` | `logic_camera` | Cinematic camera along PathNodes, or a JSON cutscene | [Camera](https://github.com/ViciousSquid/Fio/wiki/Camera), [Cutscenes](https://github.com/ViciousSquid/Fio/wiki/Cutscenes) |
| LogicSpawner | `LogicSpawner` | `logic_spawner` | Create entities at runtime | [Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner) |
| Shaker | `Shake` | `shake` | Shake the screen (camera view only) | this page, [Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker) |

## Placing and wiring

Right-click an empty spot in a 2D view:

* **Logic Entities** submenu — *LogicRelay*, *LogicTimer*, *LogicGate*, *LogicCommand*, *LogicDice*, *State Store* (a LogicState).
* **Nodes** submenu — *_Camera* (a LogicCamera) and *PathNode*.
* **Spawner** and **Shaker** are in the top level of the menu.

Wire them from the Property editor's **I/O** tab, the [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor) (`Ctrl+L`), the Logic Wizard (`Ctrl+Shift+W`), or by dragging from one to the other with `Ctrl+K`. A connection has an output, a target (name and UUID), an input, a parameter, a delay and a fire-once flag — see [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System).

All Things share these keys: `name`, `id` (UUID), `type`, `io_enabled` (default `true`; when `false` the entity sends and receives nothing). Logic entities also honour the generic inputs `Hide`, `Show`, `ToggleVisibility`, `Kill`, `SetTint` and `ClearTint`, which only set flags on them.


------------------------------------------------

## <img width="45" height="45" alt="LogicRelay" title="LogicRelay" src="https://github.com/user-attachments/assets/5e794714-b5f9-4a05-a3a8-0af16e819a10" /> LogicRelay

Fires `OnTrigger` whenever its `Trigger` input is called, unless it is disabled or has already fired as a one-shot. Use it to fan one event out to many targets, to switch a whole chain on and off from one place, or to add a named hop that `CancelPending` can cancel.

| Property | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `disabled` | bool | `false` | A disabled relay drops `Trigger` |
| `fire_once` | bool | `false` | The first `Trigger` passes; later ones are dropped until `Reset` |

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Trigger` | any (optional) | If enabled and not latched, fires `OnTrigger`, forwarding the parameter as the output's value |
| `Enable` | — | `disabled = false` |
| `Disable` | — | `disabled = true` |
| `Toggle` | — | Flips `disabled` |
| `Reset` | — | Clears the fire-once latch |
| `CancelPending` | — | Removes every queued delayed event this relay sent |

| Output | Payload | Fired when |
| :--- | :--- | :--- |
| `OnTrigger` | the `Trigger` parameter, if any | `Trigger` passes |

Notes:

* The relay is transparent to parameters: a value arriving on `Trigger` is passed through to connections on `OnTrigger` whose own parameter is blank.
* The fire-once latch is the property `_relay_fired`. It is separate from a *connection's* `fire_once` flag, and unlike that flag it is **not** cleared when Play starts: a one-shot relay that has fired stays latched until it receives `Reset` (it is put back as authored when Play stops).
* *New in 4.0.* `CancelPending` goes by UUID: it cancels this relay's own events only. (Fio 3.6 goes by **name**, so it also cancels those of another entity that shares the relay's name.) It has no effect when it is itself delivered through a delayed connection (see *Known limitations* on the I/O page).

```json
{"type": "logic_relay", "pos": [0, 0, 0],
 "properties": {"name": "Relay_1", "id": "…", "type": "logic_relay",
                "io_enabled": true, "disabled": false, "fire_once": false},
 "io_connections": []}
```

------------------------------------------------

## <img width="45" height="45" alt="LogicGate" title="LogicGate" src="https://github.com/user-attachments/assets/8ceb4c08-1524-4d53-95cc-5245ce3270df" /> LogicGate

Holds a **set of asserted input signals** and, every time a signal changes, tests that set against its logic type and fires `OnTrigger` (condition met) or `OnFalse` (not met).

| Property | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `logic_type` | string | `AND` | `AND`, `OR`, `XOR`, `NAND` or `NOR` (case-insensitive) |
| `initial_state` | string | `off` | Stored and shown in the editor; not read by the runtime |
| `disabled` | bool | absent (`false`) | Set by `Enable` / `Disable` / `Toggle` |

The 2D icon follows the type (`assets/sprites/logic_<type>.png`).

**Signals.** Each signal has a name: the input's parameter, or — when the parameter is blank — the UUID of the entity that fired the connection, or `anonymous` when there is none (for example `ent_fire` from the console). Two sources wired without parameters are therefore two distinct signals.

**Expected count.** `expected = max(1, N)` where `N` is the number of connections in the scene that call this gate's `Trigger` input (addressed by UUID or by name; counted from an index of every connection). Connections to `ClearInput`, `ToggleInput`, `Reset` and the rest are not counted. *New in 4.0:* a connection whose UUID is another object's is not counted, though it has this gate's name, so gates that share a name work.

| `logic_type` | `OnTrigger` when (`active` = number of asserted signals) |
| :--- | :--- |
| `AND` | `active >= expected` |
| `OR` | `active > 0` |
| `XOR` | `active == 1` |
| `NAND` | `active < expected` |
| `NOR` | `active == 0` |

Any other value is treated as `OR` and logs an error. The editor's *Logic Type* list may also show `NOT` and `XNOR`; neither is implemented, so both behave as `OR`.

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Trigger` | signal name (optional) | Asserts the signal (idempotent), then evaluates |
| `ClearInput` | signal name (optional) | De-asserts the signal, then evaluates |
| `ToggleInput` | signal name (optional) | Flips the signal, then evaluates |
| `Evaluate` | — | Re-tests without changing any signal |
| `Reset` | — | De-asserts every signal. Does not evaluate and fires nothing |
| `Enable` / `Disable` / `Toggle` | — | Clear / set / flip `disabled` |

| Output | Fired when |
| :--- | :--- |
| `OnTrigger` | An evaluation finds the condition met |
| `OnFalse` | An evaluation finds it not met |

Notes:

* Evaluation happens on **every** `Trigger`, `ClearInput`, `ToggleInput` and `Evaluate`, so an `OR` gate fires `OnTrigger` each time any source triggers it, and an `AND` gate fires `OnFalse` for each signal that arrives before the last one. Put a fire-once connection or a fire-once LogicRelay after the gate when the result must act once.
* A disabled gate ignores `Trigger`, `ClearInput`, `ToggleInput` and `Evaluate` (signals are not recorded). `Reset` works regardless.
* If two `Trigger` connections send the **same** explicit signal name, they assert one signal but count as two expected inputs, so an `AND` gate cannot close.
* Signal sets are kept by the gate's UUID. They are session state: cleared when Play starts and stops, and not written to maps or save games.
* Worked example: the Logic Wizard's *Puzzle Door (Multi-Switch)* and *Arena Battle* scenarios wire triggers or monster deaths into an `AND` gate that opens a door.

```json
{"type": "logic_gate", "pos": [0, 0, 0],
 "properties": {"name": "Gate_1", "id": "…", "type": "logic_gate",
                "io_enabled": true, "logic_type": "AND", "initial_state": "off"},
 "io_connections": [
   {"output": "OnTrigger", "target": "BossDoor", "input": "Open",
    "parameter": "", "delay": 0.0, "fire_once": true, "target_id": "…"}]}
```

------------------------------------------------

## <img width="45" height="45" alt="LogicTimer" title="LogicTimer" src="https://github.com/user-attachments/assets/49fd7ffe-a11a-4edd-bc8e-d58bb1aa591d" /> LogicTimer

Counts down `interval` seconds and fires `OnTimer`, repeating unless `one_shot` is set. Full reference: **[LogicTimer](https://github.com/ViciousSquid/Fio/wiki/LogicTimer)**.

| | |
| :--- | :--- |
| Properties | `interval` (1.0), `timer_enabled` (false), `start_on` (false), `one_shot` (false) |
| Inputs | `Enable`, `Start`, `Disable`, `Stop`, `Toggle`, `FireTimer`, `SetTime`, `ResetTimer`, `SetScreenText`, `ShowOnScreen`, `HideOnScreen`, `ToggleOnScreen` |
| Outputs | `OnTimer`, `OnFinished` |

------------------------------------------------

## <img width="45" height="45" alt="LogicCommand" title="LogicCommand" src="https://github.com/user-attachments/assets/4e08659a-720d-40af-a127-483dec2171dc" /> LogicCommand

Queues a [console command](https://github.com/ViciousSquid/Fio/wiki/Console-commands) to run on the next frame. Full reference: **[LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand)**.

| | |
| :--- | :--- |
| Properties | `command` (`""`), `disabled` (false) |
| Inputs | `RunCommand`, `Trigger`, `SetCommand`, `Enable`, `Disable` |
| Outputs | `OnCommand` |

------------------------------------------------

## <img width="45" height="45" alt="LogicState" title="LogicState" src="https://github.com/user-attachments/assets/fec15fb9-afa8-4b7b-8bd2-b3bf3e7e723f" /> LogicState

Typed key/value state shared by `store_name` across worlds, with arithmetic, comparison and change events. Full reference: **[LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState)**.

| | |
| :--- | :--- |
| Properties | `store_name` (the entity name), `initial_data` (`{}`), optional `capacity` (100) |
| Inputs | `SetValue`, `GetValue`, `ClearKey`, `ClearAll`, `CopyFrom`, `CopyValue`, `Increment`, `Decrement`, `Add`, `Subtract`, `Multiply`, `Divide`, `Min`, `Max`, `Clamp`, `Toggle`, `Compare`, `Exists`, `Missing`, `TestValue`, `SetObjectValue`, `GetObjectValue`, `ClearObjectState` |
| Outputs | `OnValueSet`, `OnValueChanged`, `OnValueRead`, `OnValueCleared`, `OnKeyCleared`, `OnStoreFull`, `OnKeyNotFound`, `OnTrue`, `OnFalse`, `OnCompareTrue`, `OnCompareFalse` |

------------------------------------------------

## <img width="45" height="45" alt="LogicDice" title="LogicDice" src="https://raw.githubusercontent.com/ViciousSquid/Fio/4.0-RUST-REWRITE/assets/sprites/logic_dice.png" /> LogicDice

*New in 4.0.* Rolls dice (`2d6+3`), gives random numbers and works out odds; its outputs answer with the result, and the dice can be seen falling. Full reference: **[LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice)**.

| | |
| :--- | :--- |
| Properties | `dice` (`1d20`), `target`, `twice` (`no`), `seed`, `show` (true), `label`, `box_scale`, `box_size`, `disabled` (false) |
| Inputs | `Roll`, `Check`, `RandomNumber`, `Odds`, `GetResult`, `ClearResults`, `SetDice`, `SetTarget`, `SetSeed`, `Enable`, `Disable` |
| Outputs | `OnRoll`, `OnRoll_N`, `OnSuccess`, `OnFailure`, `OnResult`, `OnNoResult` |

------------------------------------------------

## <img width="45" height="45" alt="LogicCamera" title="LogicCamera" src="https://github.com/user-attachments/assets/c1462757-f244-4df0-a6ab-fe2e1abf2b9b" /> LogicCamera

Takes the view away from the player and either plays an authored JSON cutscene (`cutscene_file`, which takes precedence) or glides along a chain of [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes) starting at `path_target`. Player input is consumed while it is active. Full reference: **[Camera](https://github.com/ViciousSquid/Fio/wiki/Camera)** and **[Cutscenes](https://github.com/ViciousSquid/Fio/wiki/Cutscenes)**; `maps/_SHOWCASE.json` contains one.

| Property | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `cutscene_file` | string | `""` | Cutscene JSON to play; when set, PathNode playback is not used |
| `path_target` | string | `""` | Name of the first PathNode of the chain |
| `speed` | float | `200.0` | World units per second along the chain |
| `fov_override` | float | `0.0` | Field of view during the sequence; `0` keeps the player's |
| `look_ahead` | bool | `true` | Look at the next node (`true`) or along the path direction (`false`) |
| `lookat_return_time` | float | `5.0` | Seconds a `LookAt` focus is held before the path facing resumes; `0` holds it indefinitely |

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Start` | — | Begins the sequence (replacing any JSON cutscene already playing). Aborts with a log line if `path_target` is not a PathNode |
| `Stop` | — | Ends the sequence and returns the view to the player; `OnFinished` is not fired |
| `Pause` / `Resume` | — | Freeze / continue the active sequence |
| `SetSpeed` | float, minimum 1 | Overrides the travel speed of the active sequence |
| `LookAt` | entity name or UUID | Faces that entity; ignored unless this camera is the active one |

| Output | Fired when |
| :--- | :--- |
| `OnStart` | The sequence begins |
| `OnReachNode` | The camera arrives at a PathNode (the node itself fires `OnCameraArrived`) |
| `OnFinished` | The sequence reaches its end |

------------------------------------------------

## <img width="45" height="45" alt="Camera" title="Spawner" src="https://github.com/user-attachments/assets/ba2fec59-e3cb-421e-9632-9fa09e568323" /> LogicSpawner

Creates `spawn_count` new entities each time `Spawn` is called. Full reference: **[Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner)**; demonstrated in `maps/Spawner_Test.json`.

| Property | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `spawn_type` | string | `Monster` | An entity class, in any case |
| `target_node` | string | `""` | PathNode whose position is used; if blank or not found the spawner's own position is used |
| `max_spawn` | int | `0` | Total spawns allowed; `0` is unlimited |
| `spawn_count` | int | `1` | Entities created by each `Spawn` (editor range 1–64) |
| `spawn_radius` | float | `0.0` | Spread, in world units: each entity of a batch is placed at a random distance up to this from the spawn point, evenly round a circle, at the same height. `0` puts them all on the point |
| `spawn_properties` | object | `{}` | Properties given to each spawned entity. For `Monster`, `"random": true` picks a random monster type and variant |
| `disabled` | bool | absent (`false`) | Set by `Enable` / `Disable`; a disabled spawner ignores `Spawn` |

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Spawn` | — | Spawns `spawn_count` entities (fewer if `max_spawn` would be passed) and indexes them into the running world |
| `Enable` / `Disable` | — | Clear / set `disabled` |
| `Toggle` | — | Flips `disabled` |
| `SetTargetNode` | PathNode name | Sets `target_node` (blank ignored) |
| `SetSpawnType` | entity class | Spawns this kind from now on |
| `SetSpawnCount` | int | Entities made by each `Spawn` |
| `SetMaxSpawn` | int | The most it will ever make; 0 is no limit |
| `ResetCount` | — | Forgets how many it has made |

| Output | Fired when |
| :--- | :--- |
| `OnSpawn` | An entity was spawned (once per entity) |
| `OnMaxReached` | `Spawn` was called with the `max_spawn` limit already reached |

The running count is the property `_spawn_count`; it is cleared each time Play starts. Spawned entities belong to the Play session: they are removed again when Play stops, so a playtest leaves the map as authored.

------------------------------------------------

## Shaker

Shakes the screen when its `Shake` input arrives, from any connection (a trigger's `OnTrigger`, a GUI button, a timer). It is purely visual: the camera view wobbles with a small rotation and offset that die away over `duration`, and the player, physics and the world are untouched, so aiming and collision are unaffected. Shakes overlap and add up, to a cap. Full reference: **[Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker)**.

| Property | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `intensity` | float, 0–1 | `0.5` | How hard the view shakes |
| `duration` | float, seconds | `1.0` | How long the shake takes to die away (0.05–10) |
| `disabled` | bool | absent (`false`) | A disabled Shaker ignores `Shake` (set with the generic `Enable` / `Disable`) |

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Shake` | intensity 0–1 (optional) | Starts a shake at this intensity, or at the entity's own `intensity` when blank, and fires `OnShake` |
| `Stop` | — | Stops every shake at once |

| Output | Fired when |
| :--- | :--- |
| `OnShake` | It starts a shake |

------------------------------------------------

## Developer notes

* **Inputs and outputs** are declared in `fio-rs/crates/fio-logic/src/registry.rs`; what each input does is in `handlers.rs` beside it, with `timing.rs` for timers and `store.rs` for LogicState.
* Enabled state for relays, gates, spawners and commands is the shared `disabled` flag.
* Session-only state: gate signals, timer countdowns, the camera sequence.

## Related

* [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) — connections, dispatch order, parameters and delays
* [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor) — the visual wiring editor
* [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes) — waypoints used by LogicCamera and LogicSpawner
* [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands) — what LogicCommand can run
