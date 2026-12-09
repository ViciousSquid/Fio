> Applies to Fio 3.6.0.0.

# Portal

A **Portal** (`type: "portal"`, class `editor.things.Portal`) is a window onto another place that the player can walk through. Two portals are linked through `portal_target`. Place one with 2D view right-click on empty space → **Portal → Portal (single)**, or **Portal Pair (linked)** for two portals already cross-linked and facing each other. Example: `maps/Portal_Test.json`. Rendering: [Portal Rendering ‐ Technical Overview](https://github.com/ViciousSquid/Fio/wiki/Portal-Rendering-%E2%80%90-Technical-Overview).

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
| `parent_mover` | string | `""` | **Attach to Mover**: rides the named mover (see below). Older maps' `parent_offset`, `parent_local_pos` and `parent_local_yaw` are no longer read. |

## Going through

Place a portal on a wall, flush with it or a little in front, as Portal 2's linked portal doors are. While a portal and its partner are open, it cuts a hole in the wall behind it for the player (`engine/portal_holes.py`), so the player walks into it and through. Closed, the wall is solid again, and a player standing in the hole is pushed back out in front of it. The hole is cut only for a portal whose frame lies along the world axes, and only out of box-shaped walls.

Walking through A puts the player at B with position, velocity and view turned by the rotation between the two portals. There is no transit cooldown: coming out of B the player moves away from it, and walking straight back in takes them back to A. Gravity stays world-down.

* **Physics bodies** (`prop_physics` and physics brushes) go through an open pair as the player does; a body bigger than the aperture does not.
* **Carried props.** A `prop_physics` the player is carrying goes through with them: once its leading face is into the aperture it comes out of the partner, still in the player's hands, turned as the player is. One too wide or tall for the aperture cannot go through: pushed up against the portal it is let go of, and stays on this side.
* **Projectiles** go through.
* **Monsters** hear a player's transit at both ends, and see, shoot and chase through an open pair when it is the shorter way to their target (`engine/portal_sight.py`). A monster's `portal_aware` setting also lets it use a PathNode seen only through a portal ([Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)).

## Riding a mover

With **Attach to Mover**, a portal rides its mover rigidly in Play: its place and facing relative to the mover, as they were when Play started, carried by the mover's slide and by its spin about any axis. It is put back when Play stops. See [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers).

## Linked portals share one active state

Portals linked by `portal_target` -- either way round, and through chains of links -- are always all active or all inactive (`editor/portal_links.py`). `Enable`, `Disable` and `Toggle` on one switch them all, as do the console commands, the property panel and linking (the newly linked portal takes the edited portal's state). Only the portal that was sent the input fires its output. A map or save whose linked portals disagree loads with all of them inactive.

A [GUI](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor) can open and close a portal with plain I/O (a button's output → `Toggle`), show whether it is open as `{Portal_A.active}`, and be seen and used through one.

## Inputs

`Enable`, `Disable`, `Toggle`, `SetColor` (color), `SetTarget` (string), `ShowRim`, `HideRim`, `SetWidth` (float), `SetHeight` (float).

## Outputs

| Output | Fired |
| --- | --- |
| `OnEnabled` / `OnDisabled` / `OnToggled` | It is sent `Enable` / `Disable` / `Toggle` (and `auto_open` opening or closing it) |
| `OnTeleport` | Something passes through |
| `OnPlayerEnter` | Once per transit when the player passes through |

Console: `portal_list`, `portal_create <name1> <name2> [x y z]`, `portal_link <name> <target>`, `portal_color <name> <R> <G> <B>`, `portal_enable <name>`, `portal_disable <name>`, `portal_delete <name> [and_pair]`. Runtime: `engine/logic_portals.py`, `engine/portal_transform.py`, `engine/portal_holes.py`, `engine/portal_sight.py`.
