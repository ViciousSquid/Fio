> Applies to Fio 4.0.

# Camera

<img width="45" height="45" alt="Camera" title="Camera" src="https://github.com/user-attachments/assets/c1462757-f244-4df0-a6ab-fe2e1abf2b9b" />

A **LogicCamera** (`type: "logic_camera"`) takes the view away from the player for a cinematic and gives it back when it stops. It either plays a [cutscene](https://github.com/ViciousSquid/Fio/wiki/Cutscenes) file or flies along a [PathNode](https://github.com/ViciousSquid/Fio/wiki/PathNodes) chain.

## Properties

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `cutscene_file` | string | `""` | A cutscene to play, as a project-relative path inside `cutscenes/` (`cutscenes/showcase.json`). |
| `path_target` | string | `""` | PathNode to start at when no cutscene file is given. |
| `speed` | float | `200.0` | Travel speed along the path. |
| `fov_override` | float | `0.0` | Field of view; `0` keeps the default. |
| `look_ahead` | bool | `true` | Face the next node while travelling. |
| `show_player` | bool | `true` | *New in 4.0.* The player's character is seen where the player stands. |
| `lookat_return_time` | float (s) | `5.0` | Time to return after a `LookAt`. |

## Inputs and outputs

| Input | Effect |
| --- | --- |
| `Start` | Begin the sequence. |
| `Stop` | Abort and return the view to the player. |
| `Pause` / `Resume` | Freeze / continue. |
| `SetSpeed` (float) | Change travel speed. |
| `LookAt` (string) | Look at the named entity. |

Outputs: `OnStart`, `OnReachNode`, `OnFinished`.

## The player's own camera

Play is seen through one of three cameras. Choose it in **View > Camera** or with the console command `cam`; a map can choose it with a [`logic_command`](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) entity.

| `cam` | Camera | What it shows |
| --- | --- | --- |
| `cam 1` | **First Person** | Through the player's eyes. Every map starts so. |
| `cam 2` | **Third Person** (*new in 4.0*) | From behind and above the player, who is drawn as a marine. |
| `cam 3` | **Overhead** | Straight down from 800 units above the player, north up. |

`cam` alone steps to the next one. A time in seconds may follow (`cam 3 0.5`); without it the change takes one second. The names of 3.6 still work: `cam overhead`, `cam fp`.

> In 3.6 `cam 2` meant "change over in two seconds". A map with that line gets Third Person in 4.0.

### Third Person

- The camera stands 240 units behind the player's eye and 48 above, looking a little further down.
- Walls, slopes, solid models and the ground bring it closer at once; it eases back out over about half a second. When it is very close the player fades out of the way.
- Aiming is the same as in First Person: shots leave from the player's eye, and the crosshair is drawn where they will land.
- Sounds are heard from the player, not from the camera.

### Overhead

- The player and, *in 4.0*, the monsters are drawn from above, lying on the ground and turning the way they face.
- *In 4.0* monsters are always the player's size from above, whatever their sprite size.
- Shots go level, there is no gun or crosshair, and the item in hand is shown in the corner.
- On a [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) map the camera never floats higher than the activation radius, and what is live follows what the screen shows.

The mode is kept in a [saved game](https://github.com/ViciousSquid/Fio/wiki/Save-Games). Code: `fio-rs/crates/fio-sim/src/play_camera.rs`.
