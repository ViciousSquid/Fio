> Applies to Fio 4.0.

# Save Games

A **saved game** captures a play session: the world as it now is plus the live state the map format never stores. Fio 4.0 and Fio 3.6 load each other's saves.

## Using it

| Console command | Effect |
| --- | --- |
| `save <name>` (`savegame`) | Write `saves/<name>.fiosave`. |
| `load <name>` (`loadgame`) | Restore it. |
| `quicksave` (`qs`) / `quickload` (`ql`) | The slot `saves/quicksave.fiosave`. |
| `saves` | List the saves. |

All are Play-mode commands and work from the Debug Console and from the in-game console. The pause menu (Esc in Play) has Save Game and Load Game slots. Saves are written whole or not at all, to a `saves` folder. *In 4.0* a save is compared and written in the background, so Play does not stop for it; closing Fio waits for one under way.

| Running | Folder |
| --- | --- |
| A packaged Fio | `saves/` in the per-user data folder: `~/Library/Application Support/Fio` (macOS), `%APPDATA%\Fio` (Windows), `$XDG_DATA_HOME/Fio` or `~/.local/share/Fio` (Linux). The first time, `.fiosave` files from the install's own `saves/` are copied there. |
| From source | `saves/` under the project folder while it can be written; otherwise the per-user folder. |

## A game's own saves

*New in 4.0.* In a game (a `.fiopak`, or a project with [`game/game.wasm`](https://github.com/ViciousSquid/Fio/wiki/Game-Code)), the saves its wires or its code make with `save` and `quicksave` belong to the whole game:

- They can be loaded in any of its worlds. A load goes to the world the save was made in, with `load` in the console and the pause menu too.
- A game keeps up to 32, and still has them after an update with the same title and author. A project's go by its folder: move the folder and it no longer finds them.
- A game never sees your own saves, or another game's.

A map by itself keeps up to 16 of its own, and they load in that map only.

## Format

A JSON document marked `"fio_savegame": true` (so a stray JSON file is never taken for a save), with `save_version` (currently **3**), `mass_unit` (`"kg"`), `save_mode`, `saved_at`, `map`, and:

| Section | Contents |
| --- | --- |
| `level` | Every brush and thing with its current properties and position (health, dead, collected, hidden ...). |
| `delta` | `delta` and `both` modes: `{"level": ...}` with only what differs from the base map. |
| `base_map` | `delta` and `both` modes, and Big World saves: the identity of the map the delta applies to. |
| `world_mode`, `cell_deltas` | Big World (streaming) saves only: `world_mode` is `"bigworld"`, which forces `delta` mode, and `cell_deltas` holds the per-cell deltas in place of `level`. |
| `player`, `player2` | Position, angle, pitch, velocity, camera height, physics/ground/water state, and the player's gravity frame (`gravity_down`) when they stand in a [Gravity Volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes). |
| `players` | *4.0, with several players.* Each one's place, health, armour, weapons, ammunition, keys and view. `player` and `player2` are still written for 3.6. |
| `runtime` | Cheat flags (`god_mode`, `buddha_mode`, `notarget`), camera mode, `active_weapon`, `weapons`, `player_ammo`, health/armour/dead, `collected_keys`, door, mover and monster states (including a monster's velocity while it falls or drifts in a gravity volume), timer states, pending I/O events, moving brushes, mover path progress, explosions, light-path progress (`light_paths`) and model rotations (`rotations`). |
| `runtime.rust` | *New in 4.0*, and ignored by 3.6: what 3.6 does not save, such as the exact times of delayed I/O, logic gates' inputs, connections that fire once, light fades, monsters' aggro and the routes they are walking, the poses of physics brushes, and what a game's [own code](https://github.com/ViciousSquid/Fio/wiki/Game-Code) asked to keep. |

On restore, only the brush keys that gameplay changes are written back onto live brushes: `hidden`, `tint`, and a gravity volume's `gravity_enabled`, `gravity_direction`, `gravity_strength` and `gravity_blend_time`. Door and mover motion is restored from their saved states.

Version history: v2 added `save_mode`; v3 stores the weapons held (`runtime.weapons`) in place of v2's `gun2_obtained`. Version 1 and 2 saves still load.

**Mass units.** Masses are kilograms. A save without `mass_unit` holds masses in the old unit: on load each thing's `mass` (in `level`, the delta's `level` and Big World cell deltas) is multiplied by 20 and the save is marked, so migrating it again changes nothing. See [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop).

## Save modes

Set by `[Settings] save_mode` in `settings.ini`:

| Mode | Stores | Needs the base map to load |
| --- | --- | --- |
| `full` (default) | The whole world plus player/runtime. | No |
| `delta` | Only the entities and brushes that differ from the base map, matched by UUID. | Yes |
| `both` | The delta and a complete fallback. | No (falls back to full) |

Loading is automatic: the mode is read from the file, a save with no mode is treated as `full`, and the base map is judged `exact`, `related` or `incompatible`. Fio asks the **Base map mismatch** question only when it cannot decide safely.

## Loading

A save is laid over a running session. Things are matched by their [stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs). A saved game names its map by its file name inside `maps/` only. A damaged save, or one from a newer Fio, is refused before anything changes.

Not kept across a save and a load:

- the speed and spin of physics bodies: each comes back at rest;
- what the player was carrying: it is put down where it was;
- shots in flight, a running cutscene and a zoomed screen;
- things made during Play after the save.

## Big World maps

A map with an enabled [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) entity saves one delta for each 512-unit cell, with parked things as they were before they were parked.

## Source

`engine/fio-format/src/savegame.rs` (the file), `engine/fio-sim/src/savegame.rs` (taking and putting back a session), `app/fio-app/src/savegame_ui.rs`.
