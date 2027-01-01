> Applies to Fio 4.0.

<img width="50" height="50" alt="image" src="https://github.com/user-attachments/assets/cd16b58e-d215-4af0-8e57-8ae26089c443" />

# Light

A `Light` is a dynamic light that shines all round, or one way as a **Spotlight**: a position, a colour, an intensity and a radius. Lights are evaluated per frame by the renderer (there are no lightmaps), can cast cube-map shadows, can project an image (a cookie), can be switched, recoloured and faded through the [I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System), can travel along a chain of [path nodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes), and can be attached to a mover brush.

To light exactly a box and nothing outside it, use a [Light Volume](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies) instead.

| | |
| :--- | :--- |
| `type` in the map | `light` |
| Editor icon | `assets/sprites/light.png` |
| Place it | 2D view right-click → **Light** |

## Properties

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `colour` | `[r, g, b]`, 0–255 | `[255, 255, 255]` | colour picker | Light colour. The renderer divides by 255 and clamps each channel to 0–1; a malformed value is read as white. The key is spelled `colour` (a stray `color` key, present in some shipped maps, is ignored) |
| `intensity` | float | `1.0` | *Intensity* spin box | Brightness multiplier. `SetBrightness` clamps to 0–10; the spin box itself does not clamp |
| `radius` | float, world units | `512.0` | *Radius* spin box | Distance at which the light's contribution reaches zero |
| `state` | string | `"on"` | *Enabled* checkbox | `"on"` or `"off"`. The renderer treats the strings `1`, `true`, `yes`, `on` (any case) and boolean `true` as on, everything else as off |
| `show_radius` | bool | `false` | *Show Radius* checkbox | Draw the radius circle in the 2D views (editor only). Legacy string values `"True"` / `"False"` are accepted |
| `casts_shadows` | bool | `false` | *Casts Shadows* checkbox | Render depth cube-map shadows from this light. A string value is read with the same truthy words as `state` |
| `shadow_map_size` | int | `0` | **Shadow Map Size** (0–4096, step 128; 0 shows as **Default (settings)**) | Shadow-map resolution per cube face for this light. `0` uses `[Renderer] shadow_map_size` in `settings.ini` (default `1024`). Other values are clamped to 64–4096. Costs 6 × size × size depth texels |
| `shadow_softness` | float | `1.25` | **Shadow Softness** (0.05–16) | Shadow edge blur radius in shadow-map pixels. Lower is sharper; higher is softer |
| `shadow_bias` | float | `1.0` | **Shadow Bias** (0.05–16) | Multiplier on the shadow's depth bias. Raise it if lit surfaces show speckled self-shadowing; lower it if thin objects near a surface lose their shadow |
| `cookie_enabled` | bool | `false` | **Project Image (Cookie)** checkbox | Project `cookie_texture` onto everything around the light. Independent of `casts_shadows`; without shadows the image lights through walls, as any non-shadow light does |
| `cookie_texture` | string | `""` | cookie image field with **Browse...** and **Clear** | A square image laid out as an octahedral map. See [Light Volumes and Cookies](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies#light-cookies) |
| `cookie_shadow_floor` | float | `0.15` | **Cookie Shadow Floor** (0–1) | How bright the image stays inside this light's own shadow (needs `casts_shadows`): 0 erases it, 1 ignores the shadow |
| `spot_enabled` | bool | `false` | **Spotlight** checkbox | *New in 4.0.* Shine one way only, in a cone. Its beam shows in [volumetric fog](https://github.com/ViciousSquid/Fio/wiki/Fog) and lights drifting dust |
| `spot_yaw`, `spot_pitch`, `spot_angle` | float, degrees | `0`, `-90`, `45` | **Spot Yaw**, **Spot Pitch**, **Spot Angle** | Which way it shines (yaw 0 is +X, 90 is -Z; pitch -90 is straight down), and how wide the cone is from edge to edge (2–170) |
| `follows_sun`, `sun_aim` | bool, `[x, y, z]` | `false`, `[0, 0, 0]` | **Follows the sun** checkbox, **Shines at** | *New in 4.0.* On a map whose sky moves the sun, the light stands in for it: it goes round the point **Shines at** on the sun's side, as far off as you placed it. It is out where the Player Start's own sun shines |
| `parent_mover` | string | `""` | *Attach to Mover* checkbox + *Parent Mover* list | Name of a mover brush the light follows during Play |
| `parent_offset` | `[x, y, z]` | `[0.0, 0.0, 0.0]` | — | Offset from the mover's centre. When empty or all zero at Play start it is computed from the light's current position and written back |
| `path_target` | string | `""` | **Follow Path** checkbox + **Path Start** list | The PathNode the light travels to first. Empty: the light stays put |
| `path_speed` | float | `64.0` | **Path Speed** (0–100000 u/s) | World units a second, times each node's Speed |
| `path_start_on` | bool | `true` | **Start moving with Play** checkbox | Off: the light waits where it is for `StartPath` |
| `hidden` | bool | absent | — | Set by `Hide` / `Show` / `ToggleVisibility` / `Kill`. A hidden light does not light or take a shadow slot **in Play**; in the editor it still lights, unless **Settings > Editor > Hidden lights give no light** is on |
| `name`, `id`, `io_enabled` | | | | Common to all Things |

The path rows are disabled while the light is attached to a mover.

## Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `TurnOn` | — | `state = "on"`; fires `OnTurnedOn` (every time, even if already on) |
| `TurnOff` | — | `state = "off"`; fires `OnTurnedOff` (every time) |
| `Toggle` | — | `TurnOff` if `state == "on"`, otherwise `TurnOn` |
| `SetBrightness` | float; blank = `1.0` | `intensity`, clamped to 0–10. `nan`, `inf` and non-numbers are ignored |
| `SetColor` | `R G B` (space-separated integers) | `colour = [r, g, b]`. Fewer than three values or a non-integer is ignored. Not clamped when stored |
| `EnableShadows` | — | `casts_shadows = true`; fires `OnShadowsEnabled` |
| `DisableShadows` | — | `casts_shadows = false`; fires `OnShadowsDisabled` |
| `ToggleShadows` | — | Whichever of the two applies |
| `FadeIn` | seconds; blank = `1.0` | Fades `intensity` up to the light's nominal intensity and sets `state = "on"`; fires `OnTurnedOn` immediately. A light that was off starts from 0 |
| `FadeOut` | seconds; blank = `1.0` | Fades `intensity` down to 0, then sets `state = "off"` and fires `OnTurnedOff` |
| `Hide` / `Show` / `ToggleVisibility` | — | Set / clear / flip `hidden` |
| `StartPath` | — | Travel along its path nodes, or carry on from where it paused |
| `StopPath` | — | Pause where it is on its path |
| `TogglePath` | — | Travel along its path, or pause |
| `Kill`, `Enable`, `Disable`, `SetTint`, `ClearTint` | | Generic inputs. `Kill` sets `hidden` and `disabled`; `disabled` and `tint` have no effect on a light |

## Outputs

| Output | Fired when |
| :--- | :--- |
| `OnTurnedOn` | `TurnOn`, a `Toggle` that turns it on, or `FadeIn` (at the start of the fade) |
| `OnTurnedOff` | `TurnOff`, a `Toggle` that turns it off, or a `FadeOut` completing |
| `OnShadowsEnabled` | `EnableShadows`, or `ToggleShadows` enabling |
| `OnShadowsDisabled` | `DisableShadows`, or `ToggleShadows` disabling |
| `OnPathNodeReached` | At each path node reached; the value is the node's name |
| `OnPathEnd` | When it reaches the end of an open path chain |

## Runtime behaviour

**Fades.** The *nominal intensity* is captured the first time `FadeIn` or `FadeOut` runs on a light in a play session: its current `intensity`, or `1.0` if that is 0. It is never saved, and forgotten when Play starts. `intensity` changes evenly over the time given. A duration of 0 (or a negative one) applies the end state at once; in that case `FadeOut` does **not** fire `OnTurnedOff`. Starting a new fade replaces the one in progress and continues from the current intensity. Fades are cleared when Play starts and stops.

After a `FadeOut` the light's `intensity` is 0. `TurnOn` only sets `state`, so it will not bring the light back; use `FadeIn` (a duration of `0` is instant) or `SetBrightness`.

**Which lights are drawn.** Lights, light-emitting Effects and glowing brushes share one list. A light contributes when its `state` is on and, in Play, it is not hidden.

* *New in 4.0:* up to 512 lights give light at once (32 at quality Low). When a map has more, the nearest shine. See [Renderer and Quality](https://github.com/ViciousSquid/Fio/wiki/Renderer).
* The world is divided into a grid of 32 × 32 cells over the floor plan, each knowing which lights reach it, so a surface is only lit by the lights near it. *New in 4.0:* a cell has no limit of its own.
* Shadows: of the lights with `casts_shadows`, the nearest to the camera get a depth cube-map each, at the light's own `shadow_map_size` or the global one. *New in 4.0:* two at a time beside the sun (at Low one: **Settings > Advanced > Shadowed lights**).

**Attached lights.** At Play start each light with a non-empty `parent_mover` is bound to the first mover brush (`is_mover`) of that name; a missing mover prints a warning and the light stays where it is. Each logic tick the light is moved to the mover's centre plus `parent_offset`. When Play stops the light returns to its authored position. `maps/dLight_Test.json` and `maps/dLight2_Test.json` are worked examples. A light attached to a mover ignores its path.

**Paths.** A light whose `path_target` names a PathNode glides from where it was placed to that node, then on along each node's `next_node`, at `path_speed` times each node's Speed, pausing for each node's Wait Time. A chain that leads back to an earlier node loops for ever; at the end of an open chain the light stays and fires `OnPathEnd`. Unlike a mover, a light glides at constant speed rather than easing in and out of each node. Only its position moves, and it returns to where it was placed when Play stops.

**After Play.** I/O inputs write the light's own properties (`state`, `intensity`, `colour`, `casts_shadows`). Stop puts the authored values back, unless *Settings → Play Modes → Restore the world when leaving Play* is off.

## In the map file

From `maps/Light_Test.json`:

```json
{
  "type": "light",
  "pos": [288.0, 272.0, -48.0],
  "properties": {
    "type": "light", "name": "Light_1",
    "id": "3d80e810-1675-4595-913a-4a59539733cc",
    "colour": [255, 255, 255], "intensity": 1.0, "radius": 1280.0,
    "state": "on", "show_radius": false, "casts_shadows": true,
    "parent_mover": "", "parent_offset": [0.0, 0.0, 0.0]
  },
  "io_connections": []
}
```

## Source

`scene.rs`, `lightgrid.rs` and `shadow_maps.rs` in `app/fio-app/src`; `light_paths.rs` and `parenting.rs` in `engine/fio-sim/src`; the inputs in `engine/fio-logic/src/handlers.rs`.

## See also

[Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [EntityTable](https://github.com/ViciousSquid/Fio/wiki/EntityTable) · [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview) · [Light Volumes and Cookies](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies) · [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference)
