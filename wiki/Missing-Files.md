> Applies to Fio 4.0.

# Missing Files

Every file Fio is asked for and does not find goes into one list: textures, sprites, sounds and music, models and their material libraries, fonts, decal images, light cookies, sky panoramas, cutscenes and maps. The first time a path is missed, Fio posts one warning toast in the [Debug Console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) saying what is missing and who wanted it. Later misses of the same path are counted silently. The `missing` console command lists everything recorded.

3.6 also looked for every file the map names when a map was loaded and when Play started. That scan is *not in 4.0 yet*: a file is reported when something asks for it, so one that is only needed late (a level changer's map) is reported late.

| | |
| :--- | :--- |
| Console | `missing`, `missing clear` |
| Where lines appear | Warning toasts in the Debug Console (the **All** and **Toasts** filters) |
| Code | `missing.rs` in `fio-rs/crates/fio-app/src` |

## The toast

The first report of a path posts one line, as a warning toast (an orange card in the Debug Console; toasts are not pop-ups):

```text
Missing sound assets/sounds/weaponswitch.mp3 (wanted by: engine sound WEAPON_SWITCH_SOUND)
```

The line is `Missing <kind> <path>`, followed by who asked for it when the loader knows. Paths are shown relative to the working directory, with `/` separators, so the renderer asking for `/abs/project/assets/x.png` and the scan asking for `assets/x.png` are the same entry.

A repeat report of a path adds nothing to the console. It increases the entry's count, and adds the requester to its list if that requester is new (up to 8 requesters per path).

A game sound that cannot be found also posts a yellow notice toast, `Sound skipped: <name> (file not found)`, once per name per level. The sound is not looked for again until the next level starts, so a file added in the meantime is picked up then.

## The `missing` command

| Command | Effect |
| :--- | :--- |
| `missing` | Lists every recorded file as one group in the Debug Console, titled `Missing files: <n>`, sorted by kind, then path. Each line reads `<kind>: <path> -- wanted by <requesters> (asked for <n>x)`. Prints `No missing files.` when the list is empty |
| `missing clear` | Forgets the whole list. A file that is still missing is reported, with a new toast, the next time it is looked for |

The list lasts for the editor session: loading another map does not clear it. It holds at most 4096 paths; past that a new path is still posted but not remembered. See [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands).

## Kinds

When a loader does not give a kind, it is worked out from the path: by folder (`music`, `sprites`, `decals`, `cookies`, `maps`, `cutscenes`, `textures`) or by suffix (`.wav`/`.ogg`/`.mp3` sound, `.obj`/`.glb`/`.gltf` model, `.mtl` material library, `.ttf`/`.otf` font, `.json` data, image suffixes texture); otherwise `file`.

`assets/textures/caulk.jpg` is never reported: it is a marker for a face drawn as nothing, not a file.
