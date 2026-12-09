> Applies to Fio 3.6.0.0.

<img width="50" height="50" src="https://github.com/user-attachments/assets/9a9603f0-a1cb-4547-98e6-f6bdb125d33d" />

# PathNodes

A **PathNode** (`type: "path_node"`, class `editor.things.PathNode`) is a point on a path. Nodes are chained through `next_node`; a chain that leads back to an earlier node loops. Place one with 2D view right-click on empty space → **Nodes → PathNode**.

## Who uses PathNodes

| User | How |
| --- | --- |
| [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) | Patrols a chain. Its `patrol_mode` (`loop`, `ping_pong`, `once`) decides what happens at the end of a chain |
| [LogicCamera](https://github.com/ViciousSquid/Fio/wiki/Camera) | Flies along a chain |
| [Light](https://github.com/ViciousSquid/Fio/wiki/Light) | Travels a chain from its `path_target` at `path_speed`, at a constant speed; I/O `StartPath`, `StopPath`, `TogglePath` |
| Mover | Follows a chain from its `path_target` (or `FollowPath`), easing in and out at every node; `MoveToPathNode` goes to one node and stops there, as a lift does ([Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers)) |
| Trigger | `Teleport` sends the player to its `target_node` |
| [Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner) | Spawns at its `target_node` |

## Properties

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `next_node` | string | `""` | Name of the next node in the chain. |
| `radius` | float | `256.0` | Arrival radius. |
| `show_radius` | bool | `false` | Draw the radius in the editor. |
| `affects_type` | string | `both` | Which monster types may use the node; a monster of another type is rejected. |
| `wait_time` | float (s) | `0.0` | How long a traveller waits on arrival. A mover sent by `MoveToPathNode` ignores it. |
| `speed` | float | `1.0` | Speed multiplier for the leg heading **to** this node (minimum 0.01). Monsters, lights and movers all apply it. |

The legacy key `patrol_speed` is no longer read; maps must use `speed`.

## Inputs and outputs

Inputs: `Enable`, `Disable`, `Toggle` (whether patrolling monsters accept the node).

| Output | Fired |
| --- | --- |
| `OnMonsterArrived` / `OnMonsterLeft` | A patrolling monster reaches / leaves the node. |
| `OnWaitStart` / `OnWaitEnd` | A wait begins / ends. |
| `OnCameraArrived` | A LogicCamera reaches the node. |
| `OnMoverArrived` | A mover reaches the node, following its path or sent by `MoveToPathNode` (value: the mover's name). Each node can then be wired on its own: in `maps/Elevator_Test.json` each floor's node opens that floor's door. |

Lights and movers report their own arrivals: both fire `OnPathNodeReached` with the node's name. The Deathmatch plugin's bot navigation uses its own waypoint entities, not PathNodes ([Deathmatch Plugin](https://github.com/ViciousSquid/Fio/wiki/Deathmatch-Plugin)).
