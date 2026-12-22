> Applies to Fio 4.0.

# Procedural level generator

The **Procedural Map Generator** builds a complete, playable level -- rooms, corridors, a Player Start, monsters and health -- as an ordinary Fio map that can be played at once or edited like any other.

Open it from **Tools > Procedural Map Generator…**, or from the **Procedural Tools** menu on the toolbar. *In 4.0* it opens as a window beside the 3D view. Each generated map loads straight away, untitled and not saved yet, and the panel stays open so you can generate again. Generating again replaces the previous generated map without asking, as long as you have not changed it; anything else unsaved gets the usual prompt. The **Steps** box adds upper floors. The first view is chosen for you (*new in 4.0*): the player starts facing the longest open view from the Player Start, not a wall.

<img src="https://github.com/user-attachments/assets/41fe367d-34dc-4ae6-89ac-35d794f80385" width="850">

## Pipeline

1. **Grid.** The world is divided into logical cells of 64 x 64 units.
2. **Rooms** are placed on the grid.
3. **Corridors** connect them, optionally through extra waypoints.
4. **Dead ends** are added for variation.
5. **Brushes** are generated from the open cells: floors, walls, ceilings. Faces that can never be seen (buried in other geometry, or facing away from the play area) get the nodraw tool texture, `tools/nodraw.jpg` ([Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures)).
6. **Upper floors** (optional): a mezzanine in some rooms, reached by steps that rise 16 units each (under the player's 18-unit step height).
7. **Entities**: Player Start, lights, monsters and health, placed inside rooms away from walls.

The generator first decides where the player can walk, then turns that into geometry.

## Parameters

Values from outside (a map's LevelChanger) are checked: unknown keys are dropped, numbers are clamped, the world is snapped to one of the three sizes, and texture names must stay inside `assets/textures`.

| Parameter | Default | Range |
| --- | --- | --- |
| `world_width`, `world_height` | 2048 | 1024, 2048 or 4096 |
| `room_count` | 14 | 8-24 |
| `min_room` | 256 | 192-320 |
| `max_room` | 384 | 256-512 (never below `min_room`) |
| `spawn_monsters`, `monster_count` | True, 4 | 1-64 |
| `spawn_health`, `health_count` | True, 6 | 1-64 |
| `wall_tex`, `floor_tex` | `default.png` | a texture name |
| `random_wall_texture`, `random_floor_texture` | False | |
| `enable_floors`, `floor_room_count`, `floor_height` | False, 2, 128 | 0-16; 16-512 (`floor_height` is not in the window) |

Each generation in the editor uses a fresh random seed.

## Generated levels in play

A [LevelChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger) with `generate_level` set continues into a newly generated level, built from its stored generator parameters, instead of loading a map.

A level the generator made and nobody edited is replaced without a question. See also `procedural.rs` and `procedural_ui.rs` in `fio-rs/crates/fio-app/src`.

## Command line

The command-line generator is a Python tool from Fio 3.6; its maps open in 4.0. (Its levels do not have 4.0's choice of first view.)

```bash
python tools/procedural_map_gen.py -o mymap.json --size large --room-count 20 --monster-count 8 --seed 123
```

`--size` is `small` (1024), `medium` (2048, default) or `large` (4096); `--width` / `--height` set a size directly. With `--seed` the same parameters reproduce the same level; without it a seed is chosen and printed.
