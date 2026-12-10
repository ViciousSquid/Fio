> Applies to Fio 3.6.0.0.

# Player Start

A **Player Start** (`type: "playerstart"`, class `editor.things.PlayerStart`) is where the player spawns when Play begins or a level is entered. A level needs at least one: with none, Play is refused with a "No Player Start" message and the editor stays as it was. Place one with 2D view right-click on empty space → **PlayerStart**. In the editor it is drawn as a player-sized model (`assets/editor/playerstart.obj`, loaded by `engine/entity_models.py`), never in Play.

## Properties

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `name` | string | generated | Identifier. A [LevelChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger)'s `destination_spawn` refers to it. |
| `angle` | float (degrees) | `0.0` | Direction the player faces on spawning. |
| `primary` | bool | `false` | The start Play begins at. Exactly one start per level is primary. |
| `creation_index` | int | assigned | Order the start was created in its level; used to break ties. |
| `io_enabled` | bool | `true` | Whether its outputs fire. |
| `sky_image` | string | absent | On the primary start only: the level's background panorama, shown in the editor and Play. **Sky image** offers None, Clouds (`assets/backgrounds/cloudy-sky-panorama.webp`), Space (`assets/backgrounds/void-panorama-q80.webp`), or **Browse...** to import a custom 360-degree image into `assets/backgrounds/`. |
| `hd_*` | | absent | On the primary start only: the level's **HD Sky** settings (see below). |
| `sky_cycle` | object | absent | On the primary start only: the time of day passing in Play -- keyframes with a sky panorama, an HD look and light colours and intensities, moved through slowly. Edited with the **Sky cycle** row (**Edit...** opens it as checked JSON). See [Sky cycle](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight#sky-cycle-time-of-day). |

## Which start is used

The rules are in `engine/player_starts.py` and are shared by the editor, the logic thread and the standalone player:

- With a name (a level change that gives `destination_spawn`): the start of that name. If none has that name the change fails; another start is never substituted.
- Without a name: the primary start. If no start is marked primary (an older map), the earliest-created one.
- `settle()` keeps the invariant after every edit: every start has a unique `creation_index`, and exactly one is primary -- the earliest-created claimant, or the earliest-created start when none claims it (the primary was deleted).

## Sky and HD Sky

The primary start holds the level's sky. Its Property editor shows the sky image row and a collapsible **HD Sky** section; other starts show neither. A map whose sky image was stored on a non-primary start (an older map) still uses it until it is edited.

**HD Sky** is drawn by the [HD_High renderer](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer); Classic keeps the values with the map and changes nothing (it draws the **Sky image** only). The keys (`engine/hd_graphics.py`) cover the sky (`hd_sky`: Panorama when the map has a sky image, otherwise None), the sun (`hd_sun`, `hd_sun_azimuth` 135, `hd_sun_elevation` 42, `hd_sun_color`, `hd_sun_intensity` 3.4, `hd_shadow_strength` 1.0), the procedural atmosphere and clouds (`hd_turbidity`, `hd_rayleigh`, `hd_mie`, `hd_mie_g`, `hd_cloud_cover`, `hd_cloud_softness`, `hd_wind_x`, `hd_wind_z`, `hd_cloud_shadows`, `hd_ground_color`), haze (`hd_haze`, `hd_haze_falloff`) and the look (`hd_exposure`, `hd_bloom`, `hd_ao`, `hd_tint`, `hd_saturation`, `hd_contrast`, `hd_vignette`, `hd_grain`). See [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight).

## Outputs

| Output | Fired |
| --- | --- |
| `OnPlayerSpawn` | When the player spawns at this start. |
| `OnPlayerDeath` | When the player dies. |

It has no inputs.

## In a map

```json
{"type": "playerstart", "pos": [0, 40, 0],
 "properties": {"name": "Start", "angle": 0.0, "primary": true}}
```

Tests: `tests/editor/test_player_start_editor.py`, `tests/engine/test_player_start_rules.py`, `tests/e2e/test_level_changer_spawns.py`.

## See also

[Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [LevelChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger) · [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight)
