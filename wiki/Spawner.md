> Applies to Fio 3.6.0.0.

<img width="50" height="50" src="https://github.com/user-attachments/assets/ba2fec59-e3cb-421e-9632-9fa09e568323" />

# Spawner

A **LogicSpawner** (`type: "logic_spawner"`, class `editor.things.LogicSpawner`) creates entities when it receives `Spawn`: at its `target_node` PathNode, or at its own position when it has none. Place one with 2D view right-click on empty space → **Spawner**. Example: `maps/Spawner_Test.json`. Handler: `editor/io_handlers.py`.

## Properties

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `spawn_type` | string | `Monster` | Entity class to create, looked up in `editor.things.ENTITY_TYPES` (case-insensitive). An unknown type logs an error and spawns nothing. |
| `spawn_properties` | object | `{}` | Properties given to each new entity. For a Monster, `"random": true` picks a random `monster_type` (human or flying) and `variant`. |
| `target_node` | string | `""` | PathNode that is the spawn point. Empty, or a name that is not found, uses the spawner's own position. |
| `spawn_count` | int | `1` | Entities made by one `Spawn`. |
| `spawn_radius` | float | `0.0` | How far around the spawn point a batch is scattered, across the floor at the same height (0: all on it). The batch is spread evenly round the circle, each at a random distance. |
| `max_spawn` | int | `0` | Limit on entities spawned in total; `0` is unlimited. A batch is cut short at the limit. |

## Inputs and outputs

| Input | Effect |
| --- | --- |
| `Spawn` | Create `spawn_count` entities (unless the limit is reached). A disabled spawner does nothing. |
| `Enable` / `Disable` | Allow / refuse spawning. |
| `SetTargetNode` (string) | Change `target_node`. |
| `Toggle` | Enable if disabled, disable if enabled. |
| `SetSpawnType` (string) | Change `spawn_type` (case-insensitive; an unknown type is ignored). |
| `SetSpawnCount` (int) | Change `spawn_count` (at least 1). |
| `SetMaxSpawn` (int) | Change `max_spawn` (0: unlimited). |
| `ResetCount` | Forget how many have been spawned, so the limit starts again. |

| Output | Fired |
| --- | --- |
| `OnSpawn` | Once for each entity created. |
| `OnMaxReached` | A `Spawn` arrived with `max_spawn` already reached. |

A [GUI](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor) shows a spawner's state as `{Spawner.spawned}`, `{Spawner.max}`, `{Spawner.remaining}` and `{Spawner.full}`, so a SPAWN button can grey itself out with **Enabled if** `!Spawner.full`.

Spawned entities are session things: they exist for the play session and are removed when Play stops. The count is kept in the runtime property `_spawn_count`.

An Effect or explosive Prop with **Leaves flames behind** ticked adds and wires a LogicSpawner of its own that scatters fires when it explodes ([Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker)).
