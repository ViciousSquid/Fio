> Applies to Fio 4.0.

<img width="50" height="50" alt="image" src="https://github.com/user-attachments/assets/c13839a3-4a4a-4ace-a20b-872e3bf3f4c1" />

# WorldChanger

A **WorldChanger** (`type: "levelchanger"`) takes the player to another map, optionally to a named [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start) there. Place one with 2D view right-click on empty space → **WorldChanger**. Examples: `maps/Office_Corridor.json`, `maps/Simple_Map_Test_Extended.json`.

## Properties

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `target_map` | string | `maps/Simple_Map_Test.json` | Map to load, inside the `maps/` folder. A bare name gets `maps/` and `.json` (`annex` is `maps/annex.json`); a path that climbs out of `maps/` is refused and nothing happens. |
| `destination_spawn` | string | `""` | Name of the Player Start to arrive at; empty uses the destination's primary start. A name that does not exist there fails the change and leaves the current world playing. |
| `usable` | bool | `false` | Whether the player can use it directly (see below). When false it only responds to I/O. |
| `radius` | float | `128.0` | Reach for direct use. |
| `show_radius` | bool | `false` | Draw the radius in the editor. |
| `delay` | float (s) | `0.0` | Wait before changing. |
| `fade_time` | float (s) | `0.5` | Fade-out before changing. |
| `generate_level` | bool | `false` | Continue into a newly generated world instead of loading `target_map`. |
| `generator_params` | object | absent | The [procedural generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator) settings for the world `generate_level` makes. Not shown in the Property editor. |

## Using it directly

With `usable` true, a player inside `radius` and facing the entity (the direction to it within 60 degrees of the view direction) sees the prompt **[E] Complete World**. Pressing Use fires `OnUse` and opens the world-complete screen; **E** continues to the target, **Esc** cancels. The player's loadout is carried across.

## Inputs and outputs

| Input | Effect |
| --- | --- |
| `Trigger` | Change world (same handler as `ChangeLevel`). |
| `ChangeLevel` | Change world. An optional parameter names another map instead of `target_map` (with the same `maps/` rules); that map is entered at its primary start, since `destination_spawn` belongs to `target_map`. A named map also overrides `generate_level`. |

| Output | Fired |
| --- | --- |
| `OnUse` | When the player uses it directly. |

## What happens on the way (*new in 4.0*)

- The next world is read **before** the open one is touched. If it cannot be opened (no such file, no Player Start of that name), Play goes on where it was and the console says why.
- The console's `map` command in Play goes through the same steps.
- Unsaved edits to the world you leave are kept in the autosave file.
- Kiosk mode stays on through a change of world.

## Example

```json
{"type": "levelchanger", "pos": [-400, 40, -400],
 "properties": {"name": "ToAnnex", "target_map": "maps/annex.json",
                "destination_spawn": "AnnexStart", "usable": true, "radius": 96.0}}
```

Code: `fio-rs/crates/fio-app/src/level_change.rs`.
