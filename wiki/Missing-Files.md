> Applies to Fio 3.6.0.0.

# Missing Files

Every file Fio is asked for and does not find goes into one list: textures, sprites, sounds and music, models and their material libraries, fonts, decal images, light cookies, sky panoramas, cutscenes, maps and the entries of a played package. The first time a path is missed, Fio posts one warning toast in the [Debug Console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) saying what is missing and who wanted it. Later misses of the same path are counted silently. The `missing` console command lists everything recorded.

Some files are only asked for late (the weapon-switch sound at the first switch, a monster's dead frame when it dies, a level changer's map when it is reached). So that these show up early, Fio also scans for every file the open map and the engine name when a map is loaded and when Play starts.

| | |
| :--- | :--- |
| The list | `engine/missing_files.py` (`report_missing`, `missing_files`, `clear_missing`, `register_engine_asset`) |
| The load and Play scan | `engine/missing_scan.py: scan_world`, called by `MainWindow.scan_missing_files` |
| Console | `missing`, `missing clear` |
| Where lines appear | Warning toasts in the Debug Console (the **All** and **Toasts** filters) |
| Tests | `tests/engine/test_missing_files.py`, `tests/editor/test_missing_files_console.py` |

## The toast

The first report of a path posts one line, as a warning toast (an orange card in the Debug Console; toasts are not pop-ups):

```text
Missing sound assets/sounds/weaponswitch.mp3 (wanted by: engine sound WEAPON_SWITCH_SOUND)
```

The line is `Missing <kind> <path>`, followed by who asked for it when the loader knows. Paths are shown relative to the working directory, with `/` separators, so the renderer asking for `/abs/project/assets/x.png` and the scan asking for `assets/x.png` are the same entry.

A repeat report of a path adds nothing to the console. It increases the entry's count, and adds the requester to its list if that requester is new (up to 8 requesters per path).

A game sound that cannot be found also posts a yellow notice toast, `Sound skipped: <name> (file not found)`, once per name per level. The sound is not looked for again until the next level starts, so a file added in the meantime is picked up then.

Without the editor (command-line tools, the headless test tier, the Android player) the line is printed as `[Missing] <kind> <path> ...` instead.

## The `missing` command

| Command | Effect |
| :--- | :--- |
| `missing` | Lists every recorded file as one group in the Debug Console, titled `Missing files: <n>`, sorted by kind, then path. Each line reads `<kind>: <path> -- wanted by <requesters> (asked for <n>x)`. Prints `No missing files.` when the list is empty |
| `missing clear` | Forgets the whole list. A file that is still missing is reported, with a new toast, the next time it is looked for |

The list lasts for the editor session: loading another map does not clear it. It holds at most 4096 paths; past that a new path is still posted but not remembered. See [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands).

## The load and Play scan

`scan_world` resolves every file below the way its own loader will: the same path rules, a loose file before the `.fiopak` archives, and an audio archive that is the only place looked for its folder when it exists. Each missing one is reported through the same list. It runs:

- after a map is loaded in the editor, before its textures are preloaded (so a missing texture is reported with the brush that uses it);
- when Play starts, on the whole authored world (a Big World map included), before the textures are preloaded.

A played package is passed to the scan, so maps and cutscenes the package holds count as found.

| What is looked for | Requester shown |
| :--- | :--- |
| Brush face textures, including per-plane textures of angled brushes | `brush <name>` (or the start of its id) and its faces |
| Each entity's billboard sprite; for a monster, every state and facing | The entity's type and name |
| Each entity's model, the model's `.mtl` and the textures it names (`map_Kd`, `map_Ka`), a glTF's external buffers, and a manual model texture | The entity, or `model <path>` for companions |
| Speaker sounds and portal transit sounds | The entity |
| Decal images and the font of a text decal | The decal |
| Effect animations (fire, orb, custom GIF) | The entity |
| Light cookies (when `cookie_enabled`) | The light |
| Sky panoramas (`sky_image`) | The entity |
| A LevelChanger's target map | The LevelChanger |
| `cutscene_file`, and the images of the cutscene's image events | The entity, or `cutscene <file>` |
| Every item of the world's item registry: world sprite, HUD sprite, muzzle flash, weapon sound | `item <id> (<name>)` |
| Terrain textures, when the map has terrain | `terrain` |
| The engine's own sounds: every `*_SOUND` / `*_SOUNDS` constant in `engine/gameplay_sounds.py`, `engine/explosions.py` and `engine/monster_constants.py` | `engine sound <constant>` |
| The sprites the 3D view loads at start-up, `water_normal.png`, the explosion texture, the HUD fonts, and any file a module registers with `register_engine_asset` | `engine ...` |

## What reports into it

Besides the scan, every loader that finds a file missing reports it on the spot:

| Kind | Reported by |
| :--- | :--- |
| `texture`, `sprite` | The renderer's texture loader (`engine/renderer/core/resources.py`), terrain colours (`engine/terrain_style.py`), an entity class's editor icon and a monster's custom sprite (`editor/things.py`), the overhead player sprite |
| `effect texture` | The renderer's effect loader |
| `model`, `material library`, `model buffer` | The renderer's model loader, collision (`engine/logic_collision.py`), the OBJ loader (a missing `mtllib`), the GLB/glTF loader (a missing external buffer) |
| `sound`, `music` | Play audio (`engine/view_audio.py`), under `assets/sounds/<name>` or `assets/music/...` as the audio looks for it |
| `HUD sprite` | The HUD (`engine/view_hud.py`) |
| `font`, `decal image` | Text decals and decal images (`engine/decal_text.py`, `engine/decal_textures.py`, `engine/decal_table.py`) |
| `light cookie` | `engine/light_cookies.py` |
| `sky image` | Both renderers, when a panorama cannot be loaded |
| `terrain stamp texture` | Terrain paint (`engine/terrain.py`) |
| `terrain paint` | Opening a map saved with terrain paint whose `.paint` file is gone, or a package map whose paint entry is missing |
| `cutscene` | The cutscene runtime (`engine/cutscene_runtime.py`) |
| `map` | Opening a map or a level change to a file that does not exist; a map missing from a played package (`engine/fiopak.py`) |
| package entries | `engine/fiopak.py: FioPackage.read_asset`, for an asset a package does not contain (kind from the path, requester `package <file> (entry)`) |
| Android player | Package sounds (`player/audio.py`) and world images (`player/render/assets.py`) |
| Qt images and icons | `engine/asset_qt.py` |

When a loader does not give a kind, it is worked out from the path: by folder (`music`, `sprites`, `decals`, `cookies`, `maps`, `cutscenes`, `textures`) or by suffix (`.wav`/`.ogg`/`.mp3` sound, `.obj`/`.glb`/`.gltf` model, `.mtl` material library, `.ttf`/`.otf` font, `.json` data, image suffixes texture); otherwise `file`.

`assets/textures/caulk.jpg` is never reported: it is a marker for a face drawn as nothing, not a file.

## For code

| Function | Use |
| :--- | :--- |
| `report_missing(path, kind=None, wanted_by='')` | Record a miss; returns `True` the first time a path is recorded. Call it on the branch where the loader already found the file missing, never as an extra probe |
| `missing_files()` | Every recorded `MissingFile` (`path`, `kind`, `wanted_by`, `count`), sorted by kind and path |
| `clear_missing()` | Forget everything; returns how many were forgotten |
| `is_reported(path)` | Whether a path is in the list |
| `register_engine_asset(path, kind=None, owner='')` | Name a fixed file the engine loads, at import time, so the scan checks it. A bare sound name means `assets/sounds/<name>` |
| `set_sink(fn)` | Send lines to `fn(category, message)` instead of the Debug Console (for tools) |

The list is thread-safe and free of GL and Qt: the logic, audio and render threads all report into it. A repeat report is a dictionary lookup and a count. In the test suite, the autouse fixture `_missing_files_start_empty` clears the list before every test.
