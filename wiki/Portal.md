> Applies to Fio 4.0.

# Portal

A **Portal** (`type: "portal"`) is a window onto another place that the player can walk through. Two portals are linked through `portal_target`. Place one with 2D view right-click on empty space → **Portal → Portal (single)**, or **Portal Pair (linked)** for two that lead to each other. The console's `portal_create` makes them too. Example: `maps/Portal_Test.json`. Rendering: [Portal Rendering ‐ Technical Overview](https://github.com/ViciousSquid/Fio/wiki/Portal-Rendering-%E2%80%90-Technical-Overview).

<img src="https://github.com/ViciousSquid/Fio/blob/2.2.0.2408/assets/__portal.gif" width="300">

In the editor a portal shows its aperture as a wireframe, not a sprite.

## Properties

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `portal_target` | string | `""` | Name of the partner portal. |
| `active` | bool | `true` | Open or closed (see below). Closed, it is a solid wall. |
| `width`, `height` | float | `128`, `256` | Aperture size. |
| `angle` | float (degrees) | `0.0` | Yaw. |
| `rotation` | [yaw, pitch, roll] | zeros | Orientation. Pitch ±90 makes a floor or ceiling portal; roll spins it about its facing axis. The view and the transit honour all three. |
| `portal_direction` | string | `both` | Which way the view renders: `forward` (this portal sees out of its target), `reverse` (the target sees out of this one), or `both`. |
| `color` | [r, g, b] 0-255 | white | Rim colour (and the **Rim** shimmer's colour). |
| `show_rim` | bool | `true` | Draw the outline. |
| `glasses` | bool | `false` | Looking into this portal shows your own glasses reflected back, like a mirror. |
| `fade_distance` | float | `2048` | How far away the view through it is drawn. It fades out over the last quarter of this distance, showing what is behind the portal, and is not rendered beyond it. |
| `transit_sound` | string | `""` | A sound played at both ends of the pair each time something goes through (from `assets/sounds` or `assets/music`, as a Speaker's). Set on either portal; the entrance's wins. The water enter/exit sounds are never played as one. |
| `auto_open` | bool | `false` | Open the portal's group while the player is within `auto_open_distance` of any of its portals, and close it beyond, firing `OnEnabled` / `OnDisabled`. While on, it decides the group's state. |
| `auto_open_distance` | float | `512` | How near the player must come for `auto_open`. |
| `shimmer` | `off` / `feather` / `rim` | `feather` | **Feather** blends the aperture's edges into what is around and behind the portal; **Rim** adds a faint rim of `color` along the edge. |
| `shimmer_pulse` | bool | `true` | A feathered edge pulses and flickers (Feather only). |
| `rim_light`, `rim_light_strength`, `rim_light_reach` | bool, float, float | `false`, `1`, `0` | **Rim gives light**: the rim lights what is around it in the portal's colour. See [Light](#light). |
| `light_through`, `light_through_strength`, `light_through_reach` | bool, float, float | `false`, `1`, `0` | **Light comes through**: the lamps of the other side shine out of it. |
| `glare`, `glare_strength`, `glare_blind`, `glare_clear`, `glare_left` | bool, 4 floats | `false`, `1`, `520`, `130`, `0` | **Door of light**: see below. |
| `parent_mover` | string | `""` | **Attach to Mover**: rides the named mover (see below). Older maps' `parent_offset`, `parent_local_pos` and `parent_local_yaw` are no longer read. |

## Going through

Place a portal on a wall, flush with it or a little in front, as Portal 2's linked portal doors are. While a portal and its partner are open, it cuts a hole in the wall behind it for the player, so the player walks into it and through. Closed, the wall is solid again, and a player standing in the hole is pushed back out in front of it. The hole is cut only for a portal whose frame lies along the world axes, and only out of box-shaped walls.

Walking through A puts the player at B with position, velocity and view turned by the rotation between the two portals. There is no transit cooldown: coming out of B the player moves away from it, and walking straight back in takes them back to A. Gravity stays world-down.

* **Physics bodies** (`prop_physics` and physics brushes) go through an open pair as the player does; a body bigger than the aperture does not.
* **What the player is carrying** goes through with them. *New in 4.0:* one too big for the aperture, as it is turned at that moment, sticks on the frame, still in the player's hands, and holds the player back until they let go of it or turn it to fit. (3.6 dropped it.)
* **Projectiles** go through.
* **Views:** up to four portals show their view at once. A portal seen through a portal, or in a [mirror](https://github.com/ViciousSquid/Fio/wiki/Mirrors), shows no view.
* **Monsters** hear a player's transit at both ends, and see, shoot and chase through an open pair when it is the shorter way to their target. A monster's `portal_aware` setting also lets it use a PathNode seen only through a portal ([Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)).

## Light

*New in 4.0.* Three ticks in the portal's properties, all off to begin with. They work in Play, at every level of [quality](https://github.com/ViciousSquid/Fio/wiki/Renderer), while the portal is open.

* **Rim gives light.** The edge lights the wall and floor around it in the portal's colour. No shadows. Example: an orange portal in a dark cellar.
* **Light comes through.** What lights the other place falls out of this portal too, with shadows. Example: a bright room behind a portal in a dark tunnel.
* **Door of light.** From afar the portal is nothing but light in its colour, and what stands before it casts a shadow. As you come near, your eyes get used to it and you see through. **Only light from** is how far off you see only light, **Clear from** how near you see through, and **Light left** how much of the light stays even then. Example: a door at the end of a tunnel that you can't look into until you stand before it.

A strength of 2 is twice as bright. A reach of 0 goes by the portal's size.

## Riding a mover

With **Attach to Mover**, a portal rides its mover rigidly in Play: its place and facing relative to the mover, as they were when Play started, carried by the mover's slide and by its spin about any axis. It is put back when Play stops. See [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers).

## Linked portals share one active state

Portals linked by `portal_target` -- either way round, and through chains of links -- are always all active or all inactive. `Enable`, `Disable` and `Toggle` on one switch them all, as do the console commands, the property panel and linking (the newly linked portal takes the edited portal's state). Only the portal that was sent the input fires its output. A map or save whose linked portals disagree loads with all of them inactive.

## Inputs

`Enable`, `Disable`, `Toggle`, `SetColor` (color), `SetTarget` (string), `ShowRim`, `HideRim`, `SetWidth` (float), `SetHeight` (float). For its light: `RimLightOn`, `RimLightOff`, `LightThroughOn`, `LightThroughOff`, `DoorOfLightOn`, `DoorOfLightOff`.

## Outputs

| Output | Fired |
| --- | --- |
| `OnEnabled` / `OnDisabled` / `OnToggled` | It is sent `Enable` / `Disable` / `Toggle` (and `auto_open` opening or closing it) |
| `OnTeleport` | Something passes through |
| `OnPlayerEnter` | Once per transit when the player passes through |

Console: `portal_list`, `portal_create <name1> <name2> [x y z]`, `portal_link <name> <target>`, `portal_color <name> <R> <G> <B>`, `portal_enable <name>`, `portal_disable <name>`, `portal_delete <name> [and_pair]`. Code: `portals.rs` and `body_transit.rs` in `engine/fio-sim/src`, `portal_holes.rs` in `engine/fio-physics/src`, `portal_views.rs` and `portal_lights.rs` in `app/fio-app/src`.
