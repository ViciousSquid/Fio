> Applies to Fio 4.0.

# Triggers & The I/O Logic System

Fio's map logic is an **Input/Output (I/O) event system**: an entity fires a named **output**, the dispatcher follows the **connections** stored on that entity, and each connection calls a named **input** on a target entity (or on every member of a group), optionally after a delay and with a parameter. Brushes (triggers, doors, movers, [gravity volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes), clip and nodraw brushes, plain brushes), [Things](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) and [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) all take part. There is no scripting language; the connections in the map file are the program.

| | |
| :--- | :--- |
| Inputs and outputs of each type | `engine/fio-logic/src/registry.rs` |
| Input handlers | `handlers.rs` in `engine/fio-logic/src`; `io_world_inputs.rs` in `engine/fio-sim/src` |
| Dispatcher | `manager.rs` in `engine/fio-logic/src` |
| Groups as targets | `groups.rs` in `engine/fio-logic/src` |
| Triggers, timers | `triggers.rs`, `timing.rs` in `engine/fio-logic/src` |

## Authoring connections

All of these edit the same connections.

1. **Property editor, I/O tab.** Select the source entity and open its **I/O** tab. *Add*, *Edit*, *Remove* and *Copy* (duplicate) manage rows; double-click edits; a right-click menu offers the same actions. The dialog has *My Output*, *Target Entity* (name or UUID, with completion and a list button), *Target Input*, *Parameter*, *Delay* (0–999 s, step 0.1) and *Only fire once per play session*. Both combo boxes are editable, so an undeclared name can be typed. Things also have an **I/O Enabled** checkbox on this tab (`io_enabled`). Brushes get the tab only when they are a trigger, door, mover or gravity volume. Below the table the tab lists the inputs the selected entity accepts. The *Target Entity* list offers group names as well as entity names (see [Targeting a group](#targeting-a-group)).
2. **[Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor)** (`Ctrl+L`, Tools → Logic Graph Editor…): drag from an output pin to an input pin, then press **Apply**.
3. **Logic Wizard** (`Ctrl+Shift+W`, Tools → Logic Wizard…): pick a scenario, assign scene entities to its roles, set per-connection delay and fire-once, and the wizard adds the connections. Scenarios:
   * **Monster Encounters** — Locked Room, Alarm System, Chain Reaction, Death Trap, Kill the Lights, Timed Patrol, Ambush Swarm
   * **Doors & Movers** — Button Door, Timed Door, Locked Door Hint, Prop Unlocks Path, Elevator, Light Switch, Respawning Prop
   * **Environment & Audio** — Flickering Light, Ambient Soundscape, Trap Corridor, Scripted Reveal, Timed Hazard
   * **Complex Logic** — Arena Battle, Security System, Puzzle Door (Multi-Switch), Gauntlet Sequence, World Exit Sequence, Relay Chain, Disable on Trigger

   With the Logic Graph open, the wizard's wires go there and reach the map when you press **Apply**. Otherwise they are written to the map with the entities it makes, as one undo step (*new in 4.0*), and the graph opens to show them.
4. **Entity linking** (`Ctrl+K`): drag from one entity to another in a 2D or 3D view.

The links between entities are drawn in the 2D and 3D views; `F12` or **View > Connection Links** turns them on and off.

**Debug → Validate All Connections…** reports every connection with a missing target (`missing_target`), an input the target type does not accept (`unknown_input`) or an output the source type does not declare (`unknown_output`), plus PathNode `next_node` links that are missing or do not point at a PathNode. Types with no registry entry are not judged. A group target is judged only when every member's type is registered; the input must then be one at least one member accepts. An entity's own I/O (a GUI face's inputs and button outputs) counts as declared.

## Connection data model

Connections live on the **source** entity.

| In memory | In the map | Type | Default | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `output_name` | `output` | string | — | Output on the source that triggers this connection |
| `target_name` | `target` | string | — | Target entity name (display, and fallback lookup) |
| `target_id` | `target_id` | string | `""` | Target entity UUID. Written only when non-empty |
| `input_name` | `input` | string | — | Input to call on the target |
| `parameter` | `parameter` | string | `""` | Value passed to the input |
| `delay` | `delay` | float, seconds | `0.0` | Wait before delivery |
| `fire_once` | `fire_once` | bool | `false` | Deliver at most once per play session |
| `_fired` | not saved | bool | `false` | Set when the connection fires; cleared at Play start |

Storage:

* **Things**: `io_connections` on the thing record, beside `type`, `pos` and `properties`.
* **Brushes**: `io_connections` on the brush record, written only when the brush has connections.

```json
{
  "type": "monster",
  "pos": [-1487.8, 102.25, 819.0],
  "properties": {"type": "monster", "name": "Monster_1", "id": "a5fb6340-6ea6-47c2-9277-fb243fb6debd"},
  "io_connections": [
    {"output": "OnDeath", "target": "Portal_1", "input": "Enable",
     "parameter": "", "delay": 1.0, "fire_once": false,
     "target_id": "2255ec35-6b25-41ef-ba13-cda9f5e355b7"}
  ]
}
```

(from `maps/_SHOWCASE.json`; a name-only connection without `target_id` is in `maps/MonsterTest.json`.)

Every entity also carries `io_enabled` (bool, default `true`). When `false` the entity neither fires outputs nor receives inputs.

## Dispatch semantics

When an entity fires an output:

1. Nothing happens if the source has `io_enabled: false`.
2. The source's connections are walked **in stored order**. Output names match case-insensitively.
3. A connection with `fire_once` that has already fired is skipped. It counts as fired from this moment, not when a delayed event is later delivered.
4. **Parameter**: the connection's own `parameter` if it is not empty; otherwise the value the output was fired with, if any. An authored parameter always wins.
5. With a `delay` the event waits in a queue. Without one the input runs at once, so chains are depth-first: everything a zero-delay connection causes finishes before the next connection of the same output is considered.

When an input is delivered:

1. **The target is looked up at delivery**, never when the event was queued, in this order: an entity by `target_id`, a group by `target_id`, an entity by name, a group by name. A group never shadows an entity of the same name. A name shared by several entities finds the last of them (things after brushes).
2. A target that cannot be found logs `I/O: Target '<name>' (id=<id>) not found!` under `Error` and the event is dropped. There are no special target names (no `!activator`, `!self`, wildcards or classname targeting). `!activator` does work inside a [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand)'s command and as a [Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner)'s target.
3. A target with `io_enabled: false` drops the event silently.
4. The entity's type decides which handler runs. A `prop_physics` is a `prop`. A brush is, in order: `clip` or `nodraw` (every face the clip or nodraw texture), `gravity`, `trigger`, `door`, `mover`, `water`, `fog`, else `brush`.
5. A `clip` or `nodraw` brush takes `Hide` and `Show` only.
6. Without a handler of the type's own, the entity's own inputs are tried (a GUI's: see [I/O one entity has of its own](#io-one-entity-has-of-its-own)), then the **generic inputs** (below). An input that is none of these is ignored without a message.

Delayed events are delivered on the 60 Hz tick, in queue order.

**Loops.** Zero-delay deliveries nest inside one another, so a zero-delay cycle (a relay wired A → B → A, a store whose `OnValueChanged` writes itself) would never end. When deliveries nest deeper than 64, the whole chain is abandoned (nothing further is delivered or queued on its behalf) and one `Error` line names the entities in the loop and suggests giving one connection a delay. A cycle that contains a delay is queued rather than nested, so it never reaches the limit and repeats indefinitely (which is how a repeating sequence can be built deliberately).

### Targeting a group

A connection's target may name a group instead of one entity. Every member then receives the input, in scene order, exactly as if it had been the target; a member that does not accept the input ignores it, so a `TurnOff` sent to a group of lights and a door turns the lights off and the door does nothing. Two kinds of group are targets:

* **Visgroups** (Scene Hierarchy, *Visgroup > New Visgroup from Selection*; see [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)): any brushes and entities. A visgroup has its own UUID, stored as the connection's `target_id`, so renaming the group keeps its connections.
* **Brush groups**: brushes sharing a `brush_group` name, by that name (see [Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)).

**Source and activator.** Each delivery knows the entity whose output it is (the source) and the entity that began the chain (the activator): the player, Prop or Monster that touched a trigger, or a Prop's collector. The activator is carried across every hop, delayed ones too; with none, it is the first source of the chain. [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) object-local inputs and unnamed [LogicGate](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) signals use them.

### Generic inputs

For any entity (except a clip or nodraw brush) whose type registers no handler for that input:

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Enable` | — | `disabled = false` |
| `Disable` | — | `disabled = true` |
| `Kill` | — | `hidden = true` and `disabled = true`. Nothing is deleted from the scene |
| `Hide` | — | `hidden = true` |
| `Show` | — | `hidden = false`; a physics body that was hidden is woken |
| `ToggleVisibility` | — | flips `hidden` (waking a physics body that becomes visible) |
| `SetTint` | `R G B` (0–255, space-separated, clamped) | `tint = [r, g, b]`; fewer than three numbers or a non-integer is ignored |
| `ClearTint` | — | removes `tint` |

An input delivered to an entity that Big World streaming has parked changes the authored value and survives the unpark.

### Play, Stop and saved games

* **Play start:** the queue, LogicGate signals and every `fire_once` mark are cleared; then `play_on_start` Speakers play, the Player Start fires `OnPlayerSpawn`, and `start_on` timers begin.
* Delayed events, timers and light fades keep running during a cinematic, while the player is dead and while the world-complete screen is up. They stop while the pause menu is open.
* **Stop** puts the world back as it was authored, whatever I/O changed, unless **Settings > Play Modes > Restore the world when leaving Play** is off.
* **[Saved games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)** keep the queue and timers and, *new in 4.0*, LogicGate signals and `fire_once` marks.

## Triggers

A trigger is a brush with `is_trigger: true` (Property editor → *Is Trigger*). Fio looks at who is inside each trigger at that trigger's own interval.

| Brush key | Default | Values | Meaning |
| :--- | :--- | :--- | :--- |
| `trigger_type` | `multiple` at runtime (the editor's combo starts at `Once`) | `Once`, `Multiple` (case-insensitive) | A `Once` trigger is spent after its first activation for the session |
| `trigger_activation` | `touch` | `touch`, `use` | Touch: an activator inside the brush AABB. Use: the player presses Use within `use_radius` while facing the centre |
| `trigger_action` | `target` | `target`, `teleport`, `hurt` | What an activation does (below) |
| `trigger_filters` | `["player"]` | any of `player`, `props`, `monsters` (list, or a comma/space-separated string) | Which entity classes can activate it |
| `trigger_poll_interval` | `1.0` | snapped to the nearest of `1.0`, `0.5`, `0.25` s | Occupancy sampling period |
| `use_radius` | `96.0` | world units | Radius of a use trigger's sphere around the brush `pos` |
| `use_label` | `""` → `Activate` | text | HUD prompt `[E] <label>` |
| `target_node` | `""` | PathNode name | Destination for `teleport` |
| `hurt_amount` (else `damage`) | `10` | integer ≥ 0 | Damage of a `hurt` trigger |
| `trigger_deletes` (**Deletes what falls in**) | `false` | bool | Physics objects that move inside are deleted until Stop, and the dead leave no body there. *New in 4.0* |
| `trigger_save` | `none` | `none`, `quicksave`, `quickload` | Queues that console command on activation |
| `disabled` | `false` | bool | A disabled trigger is not polled |
| `show_aabb_bounds` (**Show AABB**) | `false` | bool | Draws the trigger's box in the editor |

Behaviour:

* **Touch triggers** fire on the *change* of occupancy. Each entering activator activates it; each leaving one fires `OnEndTouch`. Because occupancy is sampled, entry is noticed up to one poll interval late. Disabled Props and Monsters are not counted.
* **Use triggers** never fire `OnStartTouch`/`OnEndTouch` from occupancy. A Use press activates one when the player is inside the sphere and the direction to its centre is within 60° of the view heading; the press is evaluated at the trigger's next poll. Only the player can use. The centre is the brush's `pos`, except on a trigger that is also a mover, door or physics brush: there it is the centre of the brush's current world box, so a trigger that moves is used where it has got to, not where it was placed.
* On activation, by `trigger_action`:
  * `target` — fires `OnStartTouch`, then `OnTrigger`, with the activator as chain activator.
  * `teleport` — moves the activator to `target_node` (the player's velocity is zeroed), then fires `OnTeleport`. `OnTrigger` is **not** fired.
  * `hurt` — damages who comes in by `hurt_amount`, and again while they stay inside: once per poll at the default 1.0 s interval, every 0.5 s at 0.5 s or 0.25 s. It hurts who is ticked in **Detection Filters**: Player, Monsters or both (*new in 4.0*; before, only the player was hurt). Example: spikes on a cave roof, one trigger around a group of them, Player and Monsters ticked: whoever flies into them is hurt. No output is fired and Props are unaffected. A player's armour takes its share first, and god mode ignores it.
* **Deletes what falls in** works beside any action and needs no filter. A physics object (a model or a brush) goes as soon as its middle is inside the trigger's box. An explosive barrel that respawns comes back after its usual time, and a pickup that respawns is back in its place at once. What stands in the trigger from the start and never moves stays. Example: a bottomless pit, with `hurt` at 1000 for Player and Monsters.
* Then the `trigger_save` command runs, and a `Once` trigger is spent.
* **Dolly Zoom.** A trigger can also run the Dolly Zoom (the camera moves while its field of view changes, so the background seems to stretch): tick **Dolly Zoom** (`dolly_zoom`) on the Trigger tab and set `dolly_direction`, `dolly_strength`, `dolly_max_fov`, `dolly_ease_in` and `dolly_return_time`. The 2D views show which way it runs.

## I/O reference by entity type

These tables list what each type declares: the names the I/O tab, the Logic Graph and validation offer. Input and output names are case-insensitive at runtime. "generic" marks an input served by the generic table above rather than by a handler of the type's own. Types with their own page carry the full contract there.

A Thing's type is its `properties['type']`. A `prop_physics` has exactly the `prop` inputs, outputs, handlers and validation, so a map's logic works the same whichever of the two a Prop is saved as.

### `trigger` (brush)

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Enable` / `Disable` / `Toggle` | — | Clear / set / flip `disabled` |
| `TouchTest` | — | Fires `OnTrigger` if the player, a monster or a prop its **Detection Filters** let in is inside the brush right now. A `Once` trigger that has fired does nothing |
| `Reset` | — | Re-arms a `Once` trigger that has fired: it may fire once more, on the next entry |
| `Teleport` | PathNode name; blank uses `target_node` | Teleports the **player** to that node, zeroes velocity, fires `OnTeleport` |
| `SetTargetNode` | PathNode name | Sets `target_node` (blank is ignored) |
| `Hide` / `Show` / `ToggleVisibility` | — | Set / clear / flip `hidden`; collision is rebuilt |
| `SetTint` | `R G B` | Sets `tint` |
| `ClearTint` | — | Removes `tint` |

| Output | Fired when |
| :--- | :--- |
| `OnTrigger` | A `target` trigger is activated, or `TouchTest` succeeds |
| `OnStartTouch` | A `target` trigger is activated (before `OnTrigger`) |
| `OnEndTouch` | A filtered activator leaves a touch trigger (any action) |
| `OnTeleport` | A `teleport` trigger moved an activator, or the `Teleport` input ran |

### `gravity` (brush)

A brush with `is_gravity_volume`. Full behaviour on [Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes).

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Enable` / `Disable` / `Toggle` | — | Turn the volume on / off / over (`gravity_enabled`). Off, world gravity applies inside it |
| `SetGravity` | `down`, `up`, `north`, `south`, `east`, `west` (or an alias such as `floor`, `ceiling`, `+x`), or an `x y z` vector (its nearest axis) | The way gravity pulls inside. Blends over `gravity_blend_time`; an unrecognised value is ignored |
| `FlipGravity` | — | Reverses the way gravity pulls |
| `SetStrength` | float, 0–8; blank = `1` | Share of world gravity inside the volume (`0` is zero-g). Ramps over `gravity_blend_time` |
| `SetBlendTime` | float seconds, 0–30 | Sets `gravity_blend_time` for later changes |
| `Hide`, `Show`, `ToggleVisibility`, `Kill`, `SetTint`, `ClearTint` | | generic (a hidden volume pulls nothing) |

| Output | Payload | Fired when |
| :--- | :--- | :--- |
| `OnEnabled` | — | The volume is turned on |
| `OnDisabled` | — | The volume is turned off |
| `OnGravityChanged` | the new direction | Its direction or strength changes |
| `OnPlayerEnter` | — | The player comes under the volume |
| `OnPlayerLeave` | — | The player leaves the volume |

### `door` (brush)

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Open` | — | From `closed`, `closing` or `stopped`: start opening, fire `OnOpen` |
| `Close` | — | From `open`, `opening` or `stopped`: start closing, fire `OnClose` |
| `Toggle` | — | `closed` → `Open`; `open` → `Close`; ignored while moving |
| `Stop` | — | A moving door holds where it is (`stopped`) |
| `Reverse` | — | Opening → `Close`; closing → `Open`; stopped → whichever end is further (`progress ≥ 0.5` closes); at rest → `Toggle` |
| `Lock` / `Unlock` | — | Set / clear `door_locked` |
| `SetSpeed` | float; blank = `128` | Sets `speed` |
| `Hide`, `Show`, `ToggleVisibility`, `SetTint`, `ClearTint` | as trigger | |
| `GlowOn` / `GlowOff` / `ToggleGlow` | — | Start / stop / switch glowing (stored as `glow_off`, absent while it glows). Seen only on a brush with the **Glow** shader; on any other brush the input logs that it shows nothing |
| `Enable`, `Disable`, `Kill` | — | generic |

| Output | Fired when |
| :--- | :--- |
| `OnOpen` | The door starts opening (input, Use key or auto-open) |
| `OnClose` | The door starts closing (input, or its open timer expiring) |
| `OnFullyOpen` | It reaches the open position |
| `OnFullyClosed` | It reaches the closed position |
| `OnLockedUse` | The player presses Use on a closed door with `door_locked` |

See also [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers).

### `mover` (brush)

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Open` | — | `start_on = true`, direction forward |
| `Close` | — | `start_on = true`, direction backward |
| `Toggle` | — | Flips `start_on` (runs / halts) |
| `Stop` | — | `start_on = false`; progress and direction are kept |
| `Reverse` | — | Flips the direction flag. A mover that turns (**Rotate**) turns the other way from where it is (*new in 4.0*) |
| `SetPosition` | float 0–1 (clamped) | Sets progress along the travel |
| `SetSpeed` | float ≥ 0; blank = `64` | Sets `speed` |
| `Enable` / `Disable` | — | `start_on = true` / `false` |
| `FollowPath` | PathNode name; blank uses `path_target` | Switches to PathNode-chain movement from that node |
| `MoveToPathNode` | PathNode name; blank uses `path_target` | Goes straight to that node from where the mover is now and stops there (an elevator floor): the node's next node and wait time are not followed. Fires `OnPathNodeReached` and `OnFullyOpen` on arrival. An unknown node is logged and ignored |
| `StopPath` | — | Drops path following; the mover holds position |
| `SetPathTarget` | PathNode name | Sets `path_target` (blank ignored) |
| `Hide`, `Show`, `ToggleVisibility`, `SetTint`, `ClearTint` | as trigger | |
| `GlowOn` / `GlowOff` / `ToggleGlow` | — | as door |
| `Kill` | — | generic |

| Output | Payload | Fired when |
| :--- | :--- | :--- |
| `OnFullyOpen` | — | Progress reaches the end position; also on arrival at each PathNode |
| `OnFullyClosed` | — | Progress returns to the start position; also when a PathNode chain ends |
| `OnPathNodeReached` | node name | The mover arrives at a PathNode |

### `section` (brush)

*New in 4.0.* A box round a part of the map that comes and goes as one: see [Sections](https://github.com/ViciousSquid/Fio/wiki/Sections).

| Input | Effect |
| :--- | :--- |
| `TurnOff` | Hides and switches off everything in it |
| `TurnOn` | Brings it all back, as it was |
| `Toggle` | The other of the two |

| Output | Fired when |
| :--- | :--- |
| `OnTurnedOn` | The section is turned on |
| `OnTurnedOff` | The section is turned off |

### `brush` (plain brush)

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Enable` / `Disable` | — | generic: clear / set `disabled` |
| `Toggle` | — | Flips `disabled` |
| `Kill` | — | generic |
| `Hide`, `Show`, `ToggleVisibility`, `SetTint`, `ClearTint` | as trigger | |
| `GlowOn` / `GlowOff` / `ToggleGlow` | — | as door |

No outputs. A brush with `is_fog` (set by choosing the *Fog* shader) or `is_water` resolves to the runtime type `fog` / `water`. Neither type is in `IO_REGISTRY` and neither registers handlers, so such a brush accepts the generic inputs only: `Toggle` and the glow inputs do nothing on it even though the editor (whose `get_entity_type_for_io` classifies it as `brush`) offers them, and `Hide` / `Show` go through the generic path. The editor's *Water* shader sets `shader: "Water"` but not `is_water`, so an ordinary water brush is dispatched as `brush`.

### `clip` and `nodraw` (brush)

A brush whose every face has the clip texture, or every face nodraw, is always a plain solid brush that is not drawn in Play (see [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures)).

| Input | Effect |
| :--- | :--- |
| `Hide` | Hides the brush: it stops being solid |
| `Show` | Shows the brush: it is solid again |

No outputs, and none of the generic inputs: anything else sent to it is ignored with a log line.

### Things

| Type | Inputs | Outputs | Page |
| :--- | :--- | :--- | :--- |
| `light` | `TurnOn`, `TurnOff`, `Toggle`, `SetBrightness` (float 0–10), `SetColor` (`R G B`), `EnableShadows`, `DisableShadows`, `ToggleShadows`, `FadeIn` (seconds), `FadeOut` (seconds), `Hide`, `Show`, `ToggleVisibility`, `StartPath` (travel along its path nodes, or carry on from where it paused), `StopPath` (pause on its path), `TogglePath` | `OnPathNodeReached` (payload: node name), `OnPathEnd`, `OnTurnedOn`, `OnTurnedOff`, `OnShadowsEnabled`, `OnShadowsDisabled` | [Light](https://github.com/ViciousSquid/Fio/wiki/Light) |
| `speaker` | `PlaySound`, `StopSound`, `Toggle`, `SetVolume` (float 0–1), `Hide`, `Show`, `ToggleVisibility` | `OnSoundStarted`, `OnSoundFinished` | [Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker) |
| `prop` (and `prop_physics`) | `Enable`, `Disable`, `Collect`, `Respawn`, `SetValue` (int), `Drop`, `Wake`, `Hide`, `Show`, `ToggleVisibility`, `Explode` (if Explosive), `Damage` (int amount; blank = 10; an Explosive prop explodes once it has taken its Health), `StartRotate`, `StopRotate`, `ToggleRotate`, `ReverseRotate`, `SetRotateSpeed` (degrees a second, for this Play) | `OnCarried`, `OnDropped`, `OnRest`, `OnCollected`, `OnRespawn`, `OnBurn`, `OnExplode`, `OnRotateStarted`, `OnRotateStopped`, `OnRotateBeat`, `OnPutAway` | [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop), [Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker) |
| `playerstart` | — | `OnPlayerSpawn`, `OnPlayerDeath` (`{value}`: who did it), `OnKeyDown`, `OnKeyUp` (payload: the key's name), and `OnKey_<name>` for each of its [game keys](https://github.com/ViciousSquid/Fio/wiki/Player-Start#game-keys) | [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start) |
| `levelchanger` | `Trigger`, `ChangeLevel` (optional map name) | `OnUse` | [WorldChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger) |
| `monster` | `Enable`, `Disable`, `Kill`, `SetTarget` (entity name; blank = player), `Wake`, `Sleep`, `SetHealth` (int), `GiveHealth` (int), `GiveAmmo` (int), `GiveItem`, `TakeItem`, `CheckItem` (an item's name, or `name count`), `Respawn` (optional int health), `Hide`, `Show`, `ToggleVisibility` | `OnDeath`, `OnDamaged` (`{value}`: who did it), `OnSeePlayer`, `OnLostPlayer`, `OnAttack`, `OnRespawn`, `OnPickup` (payload: the health or ammo it has now, or the item's name), `OnLowAmmo`, `OnOutOfAmmo`, `OnItemGiven`, `OnItemTaken`, `OnHasItem`, `OnItemMissing` (payload: the item's name) | [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) |
| `decal` | `SetText` (text; `\n` starts a new line), `ClearText`, `SetFont` (font name), `SetTextColor` (`Black` or `White`; anything else is black), `SetTint` (`r g b` or `#rrggbb`; blank or anything else is white, no tint), `Hide`, `Show`, `ToggleVisibility` (generic) | — | [Decals](https://github.com/ViciousSquid/Fio/wiki/Decals) |
| `path_node` | `Enable`, `Disable` (generic), `Toggle` | `OnMonsterArrived`, `OnMonsterLeft`, `OnWaitStart`, `OnWaitEnd`, `OnCameraArrived`, `OnMoverArrived` (payload: the mover's name) | [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes) |
| `portal` | `Enable`, `Disable`, `Toggle`, `SetColor` (`R G B`), `SetTarget` (portal name), `ShowRim`, `HideRim`, `SetWidth` (float ≥ 16), `SetHeight` (float ≥ 16) | `OnEnabled`, `OnDisabled`, `OnToggled`, `OnTeleport`, `OnPlayerEnter` | [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal) |
| `effect` | `SetType` (`FIRE`/`ORB`/`EXPLOSION`/`CUSTOM`/`PARTICLES`), `SetFireTexture` (1–5), `SetOrbTexture` (1–5), `SetCustomGif` (path), `SetLoop` (bool), `SetEmitter` (`NONE`/`SMOKE`/`STEAM`/`SPARKS`/`SPLASH`/`MIST`), `Hide`, `Show`, `ToggleVisibility` (generic), `Explode` (plays its explosion once, then returns to its own type unless its `return_after_explosion` box, **Burns again after exploding** / **Back to <type> after exploding**, is off) | `OnChanged` (payload: the new value), `OnExplode`, `OnExplodeFinished` | [Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker) |
| `shake` | `Shake` (intensity 0–1; blank uses its own `intensity`; ignored while disabled), `Stop` (stops every shake now) | `OnShake` | [Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker) |
| `logic_relay` | `Trigger`, `Enable`, `Disable`, `Toggle`, `Reset`, `CancelPending` | `OnTrigger` | [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) |
| `logic_gate` | `Trigger` (signal name), `ClearInput` (signal name), `ToggleInput` (signal name), `Reset`, `Evaluate`, `Enable`, `Disable`, `Toggle` | `OnTrigger`, `OnFalse` | [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) |
| `logic_timer` | `Enable`, `Disable`, `Toggle`, `FireTimer`, `Start`, `Stop`, `SetTime` (seconds), `ResetTimer`, `SetScreenText` (text), `ShowOnScreen`, `HideOnScreen`, `ToggleOnScreen` | `OnTimer`, `OnFinished` | [LogicTimer](https://github.com/ViciousSquid/Fio/wiki/LogicTimer) |
| `logic_dice` | `Roll` (dice, or empty), `Check` (a chance), `RandomNumber` (`low,high`), `Odds`, `GetResult`, `ClearResults`, `SetDice`, `SetTarget`, `SetSeed`, `Enable`, `Disable` | `OnRoll`, `OnRoll_N`, `OnSuccess`, `OnFailure`, `OnResult`, `OnNoResult` | [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) |
| `logic_swap` | `Swap`, `SwapTo` (a look), `Next`, `Restore`, `Enable`, `Disable` | `OnSwapped`, `OnSwapped_N` | [LogicSwap](https://github.com/ViciousSquid/Fio/wiki/LogicSwap) |
| `logic_command` | `RunCommand` (command line), `Trigger` (command line), `SetCommand` (command line), `Enable`, `Disable` | `OnCommand` (payload: the command line) | [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) |
| `logic_camera` | `Start`, `Stop`, `Pause`, `Resume`, `SetSpeed` (float ≥ 1), `LookAt` (entity name or UUID) | `OnStart`, `OnReachNode`, `OnFinished` | [Camera](https://github.com/ViciousSquid/Fio/wiki/Camera) |
| `logic_spawner` | `Spawn` (spawns `spawn_count` entities), `Enable`, `Disable`, `SetTargetNode` (a PathNode, any entity's name or UUID, `!activator`, `!player`), `Toggle`, `SetSpawnType` (an entity class), `SetSpawnCount`, `SetMaxSpawn` (0: no limit), `ResetCount` | `OnSpawn` (once per entity spawned; `{value}` is its UUID), `OnMaxReached` | [Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner) |
| `logic_state` | `SetValue`, `GetValue`, `ClearKey`, `ClearAll`, `CopyFrom`, `CopyValue`, `Increment`, `Decrement`, `Add`, `Subtract`, `Multiply`, `Divide`, `Min`, `Max`, `Clamp`, `Toggle`, `Compare`, `Exists`, `Missing`, `TestValue`, `SetObjectValue`, `GetObjectValue`, `ClearObjectState` | `OnValueSet`, `OnValueChanged`, `OnValueRead`, `OnValueCleared`, `OnKeyCleared`, `OnStoreFull`, `OnKeyNotFound`, `OnTrue`, `OnFalse`, `OnCompareTrue`, `OnCompareFalse` | [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) |

Every type except `clip` and `nodraw` additionally accepts the generic inputs it does not handle itself (for example `Kill` on a light, `SetTint` on a speaker).

### I/O one entity has of its own

A type's I/O is the same for every entity of that type. A brush with a [GUI face](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor), or a Prop whose model has a GUI screen, carries more, from its own authored layout. Whatever type it is, it gains:

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `SetGuiText` | `element,text` (`\n`: new line) | Sets an element's text |
| `ShowElement` / `HideElement` | element name | Shows / hides an element |
| `EnableElement` / `DisableElement` | element name | Lets a button or list be used / greys it out |
| `SetGuiBackground` | texture; empty for none | Image shown behind the GUI |
| `SelectListItem` | `list,row` (row from 0, or the item's text) | Selects a list row |
| `SetGuiParam` | `name=value` | Sets a parameter its text shows as `{param.name}` |
| `SetGuiPage` | page name | Shows another page |
| `ShowGuiImage` | a texture; empty shows the GUI again | *New in 4.0.* Fills the whole GUI with an image or a GIF |
| `HideGuiImage` | — | *New in 4.0.* Shows the GUI again |
| `ToggleElement` | element name | Shows a hidden element, hides a shown one |
| `PressElement` | `element`, `list,row` or `slider,value` | Presses a button or chooses a row, as the player would |
| `SetListItems` | `list,row\|row\|row` | Replaces a list's rows |
| `AddListItem` / `ClearList` | `list,text` / list name | Adds a row / removes every row |
| `GuiOn` / `GuiOff` / `ToggleGui` | — | Shows the GUI / blanks it (drawn dark, not usable) / switches |

| Output | Fired when |
| :--- | :--- |
| `OnGuiFocus` | The player starts aiming at the GUI |
| `OnGuiBlur` | The player stops aiming at the GUI |
| `OnGuiPage` | The GUI shows another page (payload: its name) |
| `OnGuiPress` | Any button is pressed or row chosen (payload: the element's name) |
| `OnGuiScroll` | The mouse wheel is turned over a GUI on the screen that takes the pointer (payload: how many notches down, less than 0 for up) |
| `OnUnlocked` / `OnLockedUse` | *New in 4.0*, on a GUI that needs a key: the player opens it with the key / uses it without |
| one `On<Name>` per button | That button is pressed |
| one `On<Name>Select` per list | A row of that list is chosen (payload: the row's text) |

These are offered in the I/O tab and the I/O dialog and accepted by validation. The console's `inputs` and `outputs` commands list only the type's declared I/O, not an entity's own.

## Console commands

Run from the [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console); full list on [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands).

| Command | Effect |
| :--- | :--- |
| `ent_fire <entity> <input> [parameter]` (alias `fire`) | Sends the input to the entity, exactly as a connection would |
| `send <entity> <input> [param]` | The same dispatch, addressed by name only (no UUID) |
| `toggle <entity>` | `send <entity> Toggle` |
| `inputs <entity>` / `outputs <entity>` | Lists the declared input / output names of the entity's type; generic inputs are not listed |
| `connections` (alias `list_connections`) | Lists every connection in the scene |
| `connect <source> <output> <target> <input> [delay] [param…]` | Adds a connection (`fire_once` false) with the target's UUID when the target exists; a missing target only warns. A non-numeric delay is refused. One undo step |
| `disconnect <source> [output] [target] [input]` | Removes the source's connections matching every filter given (case-insensitive; all of them with none). One undo step |

Inputs sent from the console have no source and no activator, so an unnamed LogicGate signal is filed as `anonymous` and LogicState object-local inputs log an error.

I/O activity is logged to the debug console under the `IO` category; errors use the `Error` category.

## Known limitations

* `LogicRelay.CancelPending` cancels nothing when it is itself delivered after a delay. Send it with no delay.
* A trigger's `Teleport` input acts on the player only, whatever `trigger_filters` says.

## See also

* [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities), [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState), [LogicTimer](https://github.com/ViciousSquid/Fio/wiki/LogicTimer), [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand)
* [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor), [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor)
* [Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes), [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor), [Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups), [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers)
* [Logic Thread](https://github.com/ViciousSquid/Fio/wiki/Logic-Thread), [Stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs), [Map format (.json)](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json))
