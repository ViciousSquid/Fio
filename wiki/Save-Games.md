> Applies to Fio 3.6.0.0.

# Save Games

A **saved game** captures a play session: the level as it now is plus the live state the map format never stores. Module: `engine/savegame.py`; the session operations (`save_session` / `load_session`) belong to `engine/logic_session.py`. It is engine-native: no plugin is involved.

## Using it

| Console command | Effect |
| --- | --- |
| `save <name>` (`savegame`) | Write `saves/<name>.fiosave`. |
| `load <name>` (`loadgame`) | Restore it. |
| `quicksave` (`qs`) / `quickload` (`ql`) | The slot `saves/quicksave.fiosave`. |
| `saves` | List the saves. |

All are Play-mode commands and work from the Debug Console and from the in-game console. The pause menu (Esc in Play) has Save Game and Load Game slots. Saves are written atomically (`engine.fileio.write_json_atomic`) to a `saves` folder chosen by `editor.user_paths.writable_dir`:

| Running | Folder |
| --- | --- |
| Built Fio | `saves/` in the per-user data folder: `~/Library/Application Support/Fio` (macOS), `%APPDATA%\Fio` (Windows), `$XDG_DATA_HOME/Fio` or `~/.local/share/Fio` (Linux). The first time, `.fiosave` files from the install's own `saves/` are copied there. |
| From source | `saves/` under the project folder while it can be written; otherwise the per-user folder. |

## Format

A JSON document marked `"fio_savegame": true` (so a stray JSON file is never taken for a save), with `save_version` (currently **3**), `mass_unit` (`"kg"`), `save_mode`, `saved_at`, `map`, and:

| Section | Contents |
| --- | --- |
| `level` | `EditorState.get_level_data()`: every brush and thing with its current properties and position (health, dead, collected, hidden ...). |
| `delta` | `delta` and `both` modes: `{"level": ...}` with only what differs from the base map. |
| `base_map` | `delta` and `both` modes, and Big World saves: the identity of the map the delta applies to, checked by `classify_base_map`. |
| `world_mode`, `cell_deltas` | Big World (streaming) saves only: `world_mode` is `"bigworld"`, which forces `delta` mode, and `cell_deltas` holds the per-cell deltas in place of `level`. |
| `player`, `player2` | Position, angle, pitch, velocity, camera height, physics/ground/water state, and the player's gravity frame (`gravity_down`) when they stand in a [Gravity Volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes). |
| `runtime` | Cheat flags (`god_mode`, `buddha_mode`, `notarget`), camera mode, `active_weapon`, `weapons`, `player_ammo`, health/armour/dead, `collected_keys`, door, mover and monster states (including a monster's velocity while it falls or drifts in a gravity volume), timer states, pending I/O events, moving brushes, mover path progress, explosions, light-path progress (`light_paths`), the sky cycle's clock, preview speed and the authored values of the lights it drives (`sky_cycle`), the animation clock and own colours of lights that follow a texture (`texture_lights`) and model rotations (`rotations`). |

On restore, only the brush keys that gameplay changes are written back onto live brushes: `hidden`, `tint`, and a gravity volume's `gravity_enabled`, `gravity_direction`, `gravity_strength` and `gravity_blend_time`. Door and mover motion is restored from their saved states.

Version history: v2 added `save_mode`; v3 stores the weapons held (`runtime.weapons`) in place of v2's `gun2_obtained`. Version 1 and 2 saves still load.

**Mass units.** Masses are kilograms. A save without `mass_unit` holds masses in the old unit: on load each thing's `mass` (in `level`, the delta's level and Big World cell deltas) is multiplied by 20 (`LEGACY_MASS_TO_KG`) and the save is marked, so migrating it again changes nothing (`migrate_masses`). See [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop).

## Save modes

Set by `[Settings] save_mode` in `settings.ini`:

| Mode | Stores | Needs the base map to load |
| --- | --- | --- |
| `full` (default) | The whole level plus player/runtime. | No |
| `delta` | Only the entities and brushes that differ from the base map, matched by UUID. | Yes |
| `both` | The delta and a complete fallback. | No (falls back to full) |

Loading is automatic (`restore_auto`): the mode is read from the file, a save with no mode is treated as `full`, and the base map is classified `exact`, `related` or `incompatible` (`classify_base_map`) so the loader only asks when no safe decision exists.

## Restore

A save is applied as an **overlay** onto a live, already-playing session; the scene is never rebuilt mid-flight (that would invalidate the logic thread's caches, the spatial grid and object identities). Live state is matched back to entities by their [stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs). A saved game names its map by basename inside `maps/` only. Transient keys (`_vel_y`, `_aggro_target`, `_kill`) are not saved. BigWorld's parked state is saved and restored with the world.

Tests: `tests/persistence/`, `tests/e2e/test_save_restore_in_play.py`.
