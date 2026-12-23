> Applies to Fio 4.0.

<img width="50" height="50" src="https://github.com/user-attachments/assets/ba2fec59-e3cb-421e-9632-9fa09e568323" />

# Spawner

A **LogicSpawner** (`type: "logic_spawner"`) creates entities when it receives `Spawn`: at its `target_node`, or at its own position when it has none. Place one with 2D view right-click on empty space → **Spawner**. Example: `maps/Spawner_Test.json`.

## Properties

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `spawn_type` | string | `Monster` | Entity class to create (case-insensitive). An unknown type logs an error and spawns nothing. |
| `spawn_properties` | object | `{}` | Properties given to each new entity. For a Monster, `"random": true` picks a random `monster_type` (human or flying) and `variant`. |
| `target_node` | string | `""` | Where to spawn: a PathNode, any other named entity, a UUID, `!activator` (whoever set the spawner off, such as the monster that died) or `!player`. A PathNode comes first when names are shared. Empty, or a name that is not found, uses the spawner's own position. |
| `spawn_count` | int | `1` | Entities made by one `Spawn`. |
| `spawn_radius` | float | `0.0` | How far around the spawn point a batch is scattered, across the floor at the same height (0: all on it). The batch is spread evenly round the circle, each at a random distance. |
| `max_spawn` | int | `0` | Limit on entities spawned in total; `0` is unlimited. A batch is cut short at the limit. |

In the Property editor a spawner of Monsters has a **Monster Spawn Settings** group for what each one is given, and a spawner of fires a choice of fire.

## Inputs and outputs

| Input | Effect |
| --- | --- |
| `Spawn` | Create `spawn_count` entities (unless the limit is reached). A disabled spawner does nothing. |
| `Enable` / `Disable` | Allow / refuse spawning. |
| `SetTargetNode` (string) | Change `target_node`; it takes the same words. |
| `Toggle` | Allow spawning if refused, refuse it if allowed. |
| `SetSpawnType` (string) | Spawn this kind from now on: an entity class such as `Monster` or `Prop`. A GUI list row passes its text. |
| `SetSpawnCount` (int) | Entities made by each `Spawn`. |
| `SetMaxSpawn` (int) | The most it will ever make; 0 is no limit. |
| `ResetCount` | Forget how many it has made, so `max_spawn` counts from 0 again. |

| Output | Fired |
| --- | --- |
| `OnSpawn` | Once for each entity created. `{value}` in the wire's parameter is the new entity's UUID; a blank parameter stays blank. |
| `OnMaxReached` | A `Spawn` arrived with `max_spawn` already reached. |

Spawned entities are session things: they exist for the play session and are removed when Play stops. The count is kept in the runtime property `_spawn_count`.

An Effect or explosive Prop with **Leaves flames behind** ticked adds and wires a LogicSpawner of its own that scatters fires when it explodes ([Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker)).
