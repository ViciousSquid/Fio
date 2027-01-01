> Applies to Fio 4.0.

<img width="50" height="50" alt="image" src="https://github.com/user-attachments/assets/5bee9c20-a701-4d9a-b860-a3a6381a4e79" />

# Speaker

A `Speaker` plays one audio file from `assets/sounds` or `assets/music`, either positioned in the world (volume falls off linearly to zero at `radius`, with stereo panning) or globally (same volume everywhere). Playback is started and stopped through the [I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) or automatically when Play starts.

| | |
| :--- | :--- |
| `type` in the map | `speaker` |
| Editor icon | `assets/sprites/speaker.png` |
| Place it | 2D view right-click → **Speaker** |
| Worked example | `maps/Speaker_Test.json` |

## Properties

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `sound_file` | string | `""` | read-only field + **Browse…** (or double-click a file in the Asset Browser's Audio tab) | Project-relative path of the file to play; see *Sound files* |
| `radius` | float, world units | `512.0` | *Radius* spin box | Distance at which a positioned speaker becomes inaudible. Negative values are read as 0, which is silent |
| `global` | bool | `false` | *Global* checkbox | Play without position: no falloff, no panning. `radius` is ignored |
| `show_radius` | bool | `false` | *Show Radius* checkbox | Draw the radius circle in the 2D views (editor only) |
| `volume` | float 0–1 | `1.0` | *Volume* spin box | Volume of this speaker, clamped to 0–1 when mixed |
| `looping` | bool | `false` | *Looping* checkbox | Repeat until `StopSound` |
| `play_on_start` | bool | `false` | *Play On Start* checkbox | Receive `PlaySound` when Play starts |
| `parent_mover` | string | absent | **Attach to Mover** | The sound goes along with this mover, such as a lift |
| `stops_music` | bool | `false` | **Stops other music** checkbox | *New in 4.0.* The game's own music fades out where you hear this Speaker, and in again 1.5 seconds after you have left. On a lift it ends at once for whoever is in it. Needs **Looping** |
| `walls_block` | bool | `false` | **Walls and doors block it** checkbox | *New in 4.0.* You hear it only where no wall and no closed door is between you and it. Needs **Looping**. Example: elevator music that comes out of the lift when its doors open |
| `state` | string | `"off"` | *State* text field | `"on"` / `"off"`. Written by `PlaySound` / `StopSound`; read only by `Toggle`. Authoring `"on"` does **not** start playback — use `play_on_start` |
| `name`, `id`, `io_enabled` | | | | Common to all Things |

`global` and `looping` are independent: a positioned sound can loop and a global one can play once.

## Sound files

Fio tidies `sound_file` and refuses anything outside the two audio folders:

| Authored value | Resolves to |
| :--- | :--- |
| `assets/sounds/door.wav`, `assets/music/theme.ogg` | itself |
| `sounds/engine-room.wav`, `music/theme.ogg` | `assets/sounds/engine-room.wav`, `assets/music/theme.ogg` |
| `door.wav` (bare file name, as older maps hold) | `assets/sounds/door.wav` |
| an absolute path, a drive letter, any `..` component, another folder, an extension other than `.wav` `.ogg` `.mp3` | refused: `PlaySound` logs an error and plays nothing |

Back-slashes are accepted. Sub-folders are allowed (`assets/sounds/ambience/wind.ogg`).

**Sound files:** `.wav`, `.ogg` (Vorbis; not Opus) and `.mp3`. Three to eight channels are mixed down to two.

Where the sound comes from: if `assets/sounds.fiopak` or `assets/music.fiopak` exists it is **authoritative** for its folder — the file is decoded from the archive in memory, nothing is extracted, and a loose file of the same name is not consulted. Loose files under `assets/sounds/` or `assets/music/` are used only when that folder's archive does not exist. Decoded sounds are cached for the life of the view (`sound_pool`). The contents of `assets/sounds.fiopak` (or the top level of `assets/sounds/`) are preloaded at start-up; music is loaded on first use.

A sound file that cannot be found is recorded in the [Missing files](https://github.com/ViciousSquid/Fio/wiki/Missing-Files) list, and its first report posts a warning toast to the Debug Console naming the file and who wanted it.

The Asset Browser's **Audio** tab lists sounds in three columns: the path, the length and a preview button that plays the sound and becomes a stop button while it plays. It hides the sounds the engine plays by itself in normal gameplay (water, pain, death, hit, weapon and explosion sounds), since those are not placed on speakers.

A file under `assets/music/` is *music* and is scaled by the Music volume setting; everything else by the Sound volume setting (`settings.ini` `[Audio] music_volume` / `sound_volume`, 0–100).

## Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `PlaySound` | — | Validates `sound_file`, sets `state = "on"`, queues a play request and fires `OnSoundStarted`. With an empty `sound_file` it sets `state = "on"`, logs an error and fires nothing; with a refused path it logs an error and changes nothing |
| `StopSound` | — | `state = "off"`, queues a stop request for this speaker, fires `OnSoundFinished` |
| `Toggle` | — | `StopSound` if `state == "on"`, otherwise `PlaySound` |
| `SetVolume` | float | `volume`, clamped to 0–1. `nan`, `inf` and non-numbers are ignored. Takes effect at the next `PlaySound` |
| `Hide` / `Show` / `ToggleVisibility` | — | Set / clear / flip `hidden`. Affects only the editor sprite; a hidden speaker still plays |
| `Kill`, `Enable`, `Disable`, `SetTint`, `ClearTint` | | Generic inputs; they set flags that do not affect audio |

## Outputs

| Output | Fired when |
| :--- | :--- |
| `OnSoundStarted` | `PlaySound` queued a sound |
| `OnSoundFinished` | `StopSound` ran. It is **not** fired when a non-looping sound reaches its end |

## Runtime behaviour

1. **Play start.** The world's sounds are decoded as Play starts. Every Speaker with `play_on_start` gets `PlaySound` before the PlayerStart fires `OnPlayerSpawn`, so an `OnPlayerSpawn` connection can override it.
2. **Volume and side.** A positioned sound is heard from the camera: full volume at the speaker, falling evenly to nothing at `radius`, and panned to the side it is on. The Sound or Music volume setting scales it.
3. **Looping sounds** follow the listener as it moves. A second `PlaySound` starts the loop again rather than stacking a copy, and `StopSound` stops it.
4. **One-shot sounds** get their volume and side once, as they start: moving afterwards does not change them, a second `PlaySound` overlaps the first, and `StopSound` cannot cut one short (it still sets `state` and fires `OnSoundFinished`).
5. **Leaving Play** stops every sound.

A Speaker attached to a mover sounds from wherever that is.

## In the map file

From `maps/Speaker_Test.json` (a global, looping ambience started with the world):

```json
{
  "type": "speaker",
  "pos": [0.0, -192.0, 64.0],
  "properties": {
    "type": "speaker", "name": "Speaker_1",
    "id": "cbc513bd-7671-4904-812e-920970299521",
    "sound_file": "sounds/engine-room.wav",
    "radius": 512.0, "global": true, "show_radius": false,
    "volume": 0.75, "looping": true, "play_on_start": true, "state": "on"
  },
  "io_connections": []
}
```

## Source

The crate `fio-audio` decodes, mixes and plays; `sound.rs` in `app/fio-app/src` ties it to Play.

## See also

[Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser) · [Missing Files](https://github.com/ViciousSquid/Fio/wiki/Missing-Files)
