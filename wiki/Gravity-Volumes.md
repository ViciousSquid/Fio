> Applies to Fio 3.6.0.0.

# Gravity Volumes

A **gravity volume** is a box brush inside which gravity has its own direction and strength. Gravity pulls along one of the six world axes, at a multiple of the world's gravity; strength `0` is zero-g. The player, monsters and physics bodies inside it fall that way. Outside every volume, gravity is the world's.

A volume is not solid and is not drawn in Play. It is never also a trigger, mover, door, physics brush, water or fog brush. Its I/O inputs change it while the game runs, so a button can turn a wall into the floor.

| Part | Source |
| :--- | :--- |
| Volumes, lookups, blends, I/O | `engine/gravity_volumes.py`: `GravityVolumes`, `Volume`, `GravityState` |
| The player's frame and view roll | `engine/gravity_frame.py` |
| Monsters | `engine/monster_gravity.py`: `MonsterGravity` |
| Physics bodies | `engine/physics/soma.py` (`Soma.gravity_field`) |
| Which kinds a brush may be | `engine/brush_kinds.py` |
| Where the volumes are | `engine/spatial_grid.py` |
| Gravity tab | `editor/property_editor.py`: `_create_gravity_tab` |
| Convert To | `editor/view_2d.py`: `set_brush_gravity_volume` |
| I/O type `gravity` | `editor/io_system.py`, `editor/io_handlers.py` |

## Making a volume

* **Convert To.** Select one or more brushes, right-click in a 2D view and choose **Convert To:** > **Gravity Volume**. On a volume the same menu offers **Convert back to brush**. The change is one undo step and the brushes stay selected. The toast reads "Brush made a gravity volume" (or "*N* brushes made gravity volumes").
* **Property editor.** Tick **Gravity** ("Changes gravity inside it in play") among the brush's behaviour checkboxes.

Conversion is refused, with nothing changed, if any brush is locked ("Cannot convert a locked brush") or is a trigger, mover, door, prop_physics, water or fog brush. Making a volume clears the brush's shader, colour and tint and gives its faces the `tools/gravity.jpg` tool texture. The old textures are kept and come back when it is converted back to a brush. A new volume gets the defaults in the table below.

## Gravity tab

A volume's **Property editor** shows a **Gravity** tab. Its **Shader** and **Appearance** tabs are hidden, and its **I/O** tab is shown.

| Control | Range | Key | Default |
| :--- | :--- | :--- | :--- |
| **Direction:** | **Down**, **Up**, **North**, **South**, **East**, **West** | `gravity_direction` | `down` |
| **Strength:** | 0–8, step 0.1; 0 shows as "0 (zero-g)" | `gravity_strength` | `1.0` |
| **Enabled** | checkbox | `gravity_enabled` | on |
| **Blend Time:** | 0–30 s, step 0.1 | `gravity_blend_time` | `0.5` |
| **Turn the player to the new floor** | checkbox | `gravity_reorient` | on |
| **Affects:** | **Player**, **Monsters**, **Physics** checkboxes | `gravity_affects_player`, `gravity_affects_monsters`, `gravity_affects_physics` | all on |

* **Direction.** `down` is the world's own. `up` stands things on the ceiling. `north` is +z, `south` −z, `east` +x and `west` −x; each makes that wall the floor.
* **Strength.** A multiple of world gravity: `1` is normal, `0.5` is half, `0` is zero-g inside the volume only.
* **Enabled.** Off, the volume does nothing until its `Enable` or `Toggle` input turns it on.
* **Blend Time.** How long a change of direction or strength takes, and how long the player's turn to the new floor takes. `0` is at once.
* **Turn the player to the new floor.** On, the player's view rolls so that the volume's pull is their down. Off, they fall that way but keep the world's up.
* **Affects.** A kind that is not ticked passes through the volume as if it were not there. A volume can be for physics bodies only, for example.

## In the editor

* **2D views.** A volume is drawn in translucent purple with a dashed outline when not selected. Its label reads `GRAVITY` and its direction (`GRAVITY UP`), `GRAVITY ZERO-G` at strength 0, with ` (OFF)` when disabled. Arrows show the way it pulls; a dot or a cross shows a pull toward or away from the viewer.
* **3D view.** A volume is drawn like a trigger, in its own colour, while editing. It is not drawn in Play and is not solid.
* **View filter.** **Gravity volumes** shows or hides them; see [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups).
* **Scene Hierarchy.** An unnamed volume is listed as "Gravity Volume *N*". See [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy).
* **Console.** `list` (`ents`) shows volumes as `[Gravity Volume]`; `delete all gravity` deletes every volume. See [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands).

## How gravity works inside

* **Overlaps.** Where volumes overlap, the smallest one that holds the point wins, so a volume can sit inside another.
* **Leaving.** A body that leaves a volume keeps its gravity for `GRACE_TIME = 0.2` seconds unless another volume takes over first. A body turning at a boundary does not flicker between the two.
* **Changing direction.** A new direction does not snap. The volume's strength fades to nothing over half the blend time and comes back, the new way, over the other half. What is inside floats for a moment, then falls the new way.
* **Changing strength.** A new strength ramps over the whole blend time.
* **Hidden volumes.** A hidden volume (the generic `Hide` input) pulls nothing.
* **World gravity.** Strength multiplies the world's gravity, 800 units/s² down by default. `phys_gravity <units/s²>` sets the physics world's gravity in Play (clamped to −5000…5000; `0` disables it). There is no console command for volumes themselves. See [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics).
* **Size.** A volume too large for the spatial grid to file is left out, and the grid prints a `[SpatialGrid]` message naming its size.
* **Cost.** A map without a gravity volume pays nothing: every consumer tests one flag and takes its usual path.

## The player

The player's physics runs in a *gravity frame*: a quarter-turn rotation whose down is the volume's down. The same movement, step and collision code runs in that frame, and the result is carried back to the world.

* **Turning.** When the pull changes and **Turn the player to the new floor** is on, the player turns to stand on the new floor if their hull fits there (where they are, or a little toward or away from the new floor). The view rolls round over `ROLL_TIME = 0.35` seconds and keeps looking at the same place.
* **No room.** If the hull does not fit, or the volume does not turn the player, the volume's pull is added to the player's velocity in the world. They are pushed toward the new floor until there is room to stand on it.
* **Outputs.** `OnPlayerEnter` and `OnPlayerLeave` fire for the primary player only. Split-screen Player 2 is tracked separately and takes the volume's gravity too.
* **Portals.** Coming out of a [portal](https://github.com/ViciousSquid/Fio/wiki/Portal) carries the view through, and the frame of the volume at the exit is taken at once if the hull fits. Arriving rolled over in a volume whose up is the other way, the view rolls round to the new floor.

## Monsters

A walker falls along the volume's down at its strength onto whatever is floor for it, walks in that floor plane and holds off a target it cannot reach. In zero-g a walker drifts. A flyer never falls; it hovers above its target along its own up. A monster's sprite stands along its up. Full detail on [Monster AI Thread](https://github.com/ViciousSquid/Fio/wiki/Monster-AI-Thread#gravity-volumes).

## Physics bodies

Physics props (`prop_physics`) and physics brushes inside a volume that affects physics fall along its down at its strength. Each awake falling body asks the volume field for its gravity once a physics step, with the same grace on leaving that the player has. What "down", "under", "lying" and "standing up" mean is taken along each body's own down. A change of direction, or enabling or disabling the volume, wakes the bodies resting in it; each is given a small spin and drift so that it tumbles rather than falling straight. See [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics).

## Bots

[Deathmatch](https://github.com/ViciousSquid/Fio/wiki/Deathmatch-Plugin) bots are tracked like players. A volume that affects the player affects bots too, and each bot's sprite stands along its gravity's up. In a LAN game each fighter's gravity frame is sent with it.

## I/O

The I/O type is `gravity`. `SetGravity` takes a direction, an alias (`floor`, `ceiling`, `n`, `s`, `e`, `w`, `u`, `d`, `+x`, `-x`, `+y`, `-y`, `+z`, `-z`) or an `x y z` vector, which is taken to its nearest axis.

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Enable` / `Disable` / `Toggle` | — | Turn the volume on / off / over (`gravity_enabled`). Off, world gravity applies inside it |
| `SetGravity` | a direction, alias or vector | The way gravity pulls inside. Blends over `gravity_blend_time`; an unrecognised value is ignored |
| `FlipGravity` | — | Reverses the way gravity pulls |
| `SetStrength` | float, 0–8; blank = `1` | Multiple of world gravity inside the volume (`0` is zero-g). Ramps over `gravity_blend_time` |
| `SetBlendTime` | float seconds, 0–30 | Sets `gravity_blend_time` for later changes |
| `Hide`, `Show`, `ToggleVisibility`, `Kill`, `SetTint`, `ClearTint` | | generic (a hidden volume pulls nothing) |

| Output | Payload | Fired when |
| :--- | :--- | :--- |
| `OnEnabled` | — | The volume is turned on |
| `OnDisabled` | — | The volume is turned off |
| `OnGravityChanged` | the new direction | Its direction or strength changes |
| `OnPlayerEnter` | — | The player comes under the volume |
| `OnPlayerLeave` | — | The player leaves the volume |

Connections are made on the volume's **I/O** tab. See [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System).

## Play, Stop and save games

* **Play and Stop.** Play keeps each volume's authored settings, and Stop puts them back, so what I/O changed during a session does not stay in the map.
* **Live state.** A volume's live `gravity_enabled`, `gravity_direction`, `gravity_strength` and `gravity_blend_time` are written back onto its brush, so a save game carries them. A blend in progress is saved as its target, so loading finishes it.
* **The player.** A save made inside a volume stores the player's frame as `gravity_down`; loading stands the player in it again.
* **Monsters.** A monster's fall speed under a volume is saved as `gravity_vel`.

See [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games).

## Test map

`maps/gravity_test.json` is built by `tools/make_gravity_test_map.py` (`python tools/make_gravity_test_map.py [OUT.json]`; `--no-volume` leaves the volume out to compare the same room under world gravity).

* A hall with normal gravity opens through a doorway into a 768-unit cube chamber filled by the volume `GravityChamber`. It starts with gravity `up` and a blend time of 0.6 s, so the chamber's crates and drums rest on its ceiling.
* Inside, use-buttons `Btn_North`, `Btn_East`, `Btn_South` and `Btn_West` sit low on each wall, and `Btn_Floor_Down` and `Btn_Ceiling_Up` sit on the floor and ceiling near the north wall. Each sends `SetGravity` with its direction and `SetStrength 1`.
* A console in the hall, outside the volume, has `Console_Down`, `Console_Up`, `Console_ZeroG` (`SetStrength 0`) and `Console_OnOff` (`Toggle`).
* `Portal_Hall` leads to `Portal_Chamber`, which is rolled 180° near the chamber ceiling: you come out upside down, onto the ceiling.
* Physics crates and drums are inside, with one of each in the hall (unaffected), and a walking and a flying monster, both non-hostile.

## Tests

`tests/engine/test_gravity_volume_runtime.py`, `tests/engine/test_gravity_session.py`, `tests/engine/test_gravity_player.py`, `tests/engine/test_gravity_affects.py`, `tests/engine/test_monster_gravity.py`, `tests/editor/test_gravity_volume_editor.py`, `tests/persistence/test_monster_gravity_save.py`, `plugins/deathmatch/tests/test_ctf_gravity.py`.

## See also

* [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System)
* [Monster AI Thread](https://github.com/ViciousSquid/Fio/wiki/Monster-AI-Thread)
* [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics)
* [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures)
* [Logic Thread](https://github.com/ViciousSquid/Fio/wiki/Logic-Thread)
