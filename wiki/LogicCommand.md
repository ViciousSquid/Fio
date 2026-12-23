> Applies to Fio 4.0.

<img width="50" height="50" alt="image" src="https://github.com/user-attachments/assets/4e08659a-720d-40af-a127-483dec2171dc" />

# LogicCommand

`LogicCommand` is a [logic entity](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) that runs a [console command](https://github.com/ViciousSquid/Fio/wiki/Console-commands) when one of its inputs fires. It is the bridge from the [I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) to everything the console can do: camera modes (`cam 2`), HUD (`hudstyle 3`, `message …`), fog and ambient (`r_fogcolor 40 30 60`), saves (`quicksave`), level changes (`map …`), and the [game commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands#game-commands): give, take, hurt, push, respawn, clone, speed, sound and more.

| | |
| :--- | :--- |
| `type` in the map | `logic_command` |
| Editor icon | `assets/sprites/logic_command.png` |
| Place it | 2D view right-click → Logic Entities → **LogicCommand** |

## Properties

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `command` | string | `""` | *Command* text field | Command line run when the input carries no parameter |
| `disabled` | bool | `false` | *Disabled* checkbox | When set, `RunCommand` / `Trigger` do nothing |
| `name`, `id`, `io_enabled` | | | | Common to all Things |

## Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `RunCommand` | command line (optional) | Queues the parameter, or `command` when the parameter is blank, then fires `OnCommand` |
| `Trigger` | command line (optional) | The same as `RunCommand`, so a generic trigger chain can drive the entity |
| `SetCommand` | command line | Sets `command` (stripped; a blank parameter clears it). Runs nothing |
| `Enable` | — | `disabled = false` |
| `Disable` | — | `disabled = true` |

## Outputs

| Output | Payload | Fired when |
| :--- | :--- | :--- |
| `OnCommand` | the command line that was queued | After a command has been queued |

## Behaviour

1. If `disabled` is set, nothing happens.
2. The command line is the connection's parameter if non-empty, otherwise the `command` property; leading and trailing whitespace is stripped.
3. If the result is empty, `LogicCommand '<name>': no command to run.` is logged under `IO` and `OnCommand` is **not** fired.
4. Otherwise the line joins the console-command queue and `OnCommand` fires at once, with the line as its value. The queue holds at most 256 lines between frames; past that the oldest are dropped, so a timer firing every tick cannot grow it without bound.
5. The queue is run once per drawn frame, so the command runs up to one frame after the input.

Consequences:

* `OnCommand` means *queued*, not *finished*. A connection hanging off it runs before the command does.
* Because a blank connection parameter inherits the value of the output that fired it (parameter pass-through), wiring a value-carrying output such as `LogicState.OnValueRead` into `RunCommand` or `Trigger` runs that value as the command line. Give the connection an explicit parameter, or leave it blank on purpose to run a stored command.
* An unknown command logs `Unknown command: <cmd>` and is otherwise harmless.

### Who set it off: `!activator`

The word `!activator` in a command line is replaced, when the line is queued, by whoever began the chain: an entity's UUID, or `!player` when it was the player. So one LogicCommand serves every monster, door or button wired to it:

```text
Monster.OnDamaged       → Cmd.RunCommand   (parameter: "setprop !activator team 2")
TriggerBrush.OnTrigger  → Cmd.RunCommand   (parameter: "setpos !activator arrivals")
Spawner.OnSpawn         → Cmd.RunCommand   (parameter: "walkto {value} gate")
```

`OnSpawn` gives the new entity's UUID as `{value}` ([Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner)).

*New in 4.0:* a command runs after the tick that asked for it and before the next one, whatever the frame rate. What a command itself asks of the console runs one tick later. So a world plays the same on a fast computer and a slow one.

### Commands a map may not run

`bind`, `r_renderer`, `phys_mode`, `vsync`, `r_vsync`, `quit`, `botdebug`, `monsterdebug`, `condump`, `r_nativekiosk`, `play`, `stop`, `pick` and `clear` are refused when they come from map logic (`'<cmd>' cannot be run by map logic.`). For a Quit in a game's own menu there is `quitgame`, which asks the player first. Commands that normally write `settings.ini` (`hudstyle`, `hudopacity`, `hudfade`, `fps`) apply for the session without saving the preference when a map runs them. The `map` command issued by a map is treated like a LevelChanger's level change.

*New in 4.0:* a `setprop` run by a map cannot change `id`, `type`, `io_connections`, `bw_active` or any property whose name begins with `_`. View settings a map changes (fog, view distance, ambient light, shadows, wireframe, water, reflections and the like) last until that Play ends; then the user's own come back.

A `save`, `quicksave`, `load` or `quickload` run by a map uses that map's own save slots, named `loose-<map>-<code>-<name>` (`<name>` is `quicksave` for the quick commands; the code tells apart two maps of one name in different folders; older saves named `map-<map>-<name>` still load), so a map's checkpoint never overwrites the user's own saves and its `load` reads only its own. A map may keep at most 16 slots; past that only an existing slot can be written, and the `save` is refused with an error line.

## In the map file

```json
{
  "type": "logic_command",
  "pos": [-448.0, -96.0, -176.0],
  "properties": {
    "type": "logic_command", "io_enabled": true,
    "name": "LogicCommand_1", "id": "402c3c0e-4aa7-46f2-915d-16817c6d9e9f",
    "command": "hudstyle 3", "disabled": false
  },
  "io_connections": []
}
```

This is from `maps/Key_Test.json`, where the PlayerStart's `OnPlayerSpawn` is connected to `LogicCommand_1.RunCommand` with a blank parameter, so `hudstyle 3` runs when the level starts. `maps/MonsterTest.json`, `maps/Topdown_example.json` and `maps/_SHOWCASE.json` also use the entity.

## Example

```text
TriggerBrush.OnTrigger → CameraCmd.RunCommand   (parameter: "cam 2")
```

or leave the parameter blank and set `command` to `cam 2`. `Disable` silences the entity; `Enable` restores it.

## Source

`console.rs` and `console_cmds.rs` in `fio-rs/crates/fio-app/src`; the inputs are in `fio-logic/src/handlers.rs`.
