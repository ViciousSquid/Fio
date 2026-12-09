<!-- On the GitHub wiki this page is Basic-concept:--Brushes.md. Stored here without the colon, which a Windows checkout cannot hold. -->
> Applies to Fio 3.6.0.0.

# Basic concept: Brushes

A **brush** is a convex solid: the building block of walls, floors, doors and volumes. In a map it is a record in `brushes`; in memory a dict shared by the editor, the logic thread, the renderer and plugins. Modules: `engine/brush_geometry.py` (shape), `engine/brush_faces.py` (materials), `engine/brush_placement.py` (where it is), `engine/brush_kinds.py` (which kinds a brush can be at once).

## Forms

- **Box**: `pos` (centre) and `size`. Its six faces are named `north`, `south`, `east`, `west`, `top`, `down`, and each face's material is kept per tag (`textures`, `uv_scale`, `uv_shift`, `uv_angle`, `uv_natural`).
- **Angled (convex)**: a box that has been clipped, rotated or had its vertices moved gains `geometry.planes`. The planes are in the **brush's own frame, centred on `pos`**, and each plane carries its face's whole material record (`texture`, scale, shift, angle, `uv_u` / `uv_v`). The per-tag copies are dropped, and `size` is a derived copy of the shape's bounds. This is map version 5; older maps stored world-space planes and are converted on load.
- **Curve**: a brush dict carrying a `patch` block (a grid of Bezier control points). Its box is derived from the control points. A curve is a surface only: it has a material, a colour, **Collision** on or off and **Lock**, and no behaviour or shader. See [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves).

`box_to_geometry` promotes a box, `drop_geometry` returns a convex brush that is still a box to the compact form. `get_convex(brush)` gives the shape in world space, `local_convex(brush)` in its own frame.

## Editing

- **Brush tool** (2 or Shift+B): drag in a 2D view to draw. A plain click starts a new brush even on top of one; Shift+click selects.
- **Move / resize** with the handles; arrow keys nudge by a grid step. `G`, `[` and `]` control the grid.
- **Clip** (X): cut a brush with a plane; Enter keeps one side, Shift+Enter both.
- **Component modes** (3, 4, 5 or Shift+V, Shift+E, Shift+F, or Q to step): move vertices, edges and faces. The result stays convex.
- **Subtract**: cuts the selected brush out of the brushes it overlaps (CSG). A brush with `operation: "subtract"` carves the others.
- **Room** turns the selected brush into six walls of the thickness you choose and hangs lights from the ceiling; **Hollow** makes the same shell without lights.
- **Textures** per face from the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser), adjusted in the Surface Inspector ([Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing)). `tools/nodraw.jpg` hides a face in Play ([Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk)).
- Hide (H), lock and tag brushes from the [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy), and attach them to one another with [Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups).
- Right-click a selected brush in a 2D view to make it a curve (**Cylinder**, **Bevel**, **Mesh**) or **Convert To:** a **Light Volume** (a light that lights exactly its box, which replaces the brush; see [Light Volumes and Cookies](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies)), a **Terrain** covering its footprint, a **Prop Physics** brush or a **Gravity Volume**.

## Look

| Key | Meaning |
| --- | --- |
| `shader` | `<None>`, `Glass`, `Glow`, `Water` or `Fog`, chosen in the Property editor's General tab. Water and Fog brushes are not solid; water is swimmable and drawn by the water pass. Each shader has its own settings on the Shader tab |
| `colour` | The brush's colour (Appearance tab). The console's `tint` command writes the legacy `tint` override |
| `is_water`, `is_fog` | Legacy flags from older maps, still read: a brush is water if it has `is_water`, the Water shader, or a water texture on a face (`engine.constants.is_water_brush`), and fog if it has `is_fog` or the Fog shader |

## Brush entities

Flags on the record give a brush a behaviour ([Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor)):

| Flag | Becomes | Notes |
| --- | --- | --- |
| `is_trigger` | Trigger volume | Not solid, never drawn in Play. `trigger_type`, `trigger_activation` (`touch` / `use`). Outputs `OnTrigger`, `OnStartTouch`, `OnEndTouch`, `OnTeleport`. |
| `is_door` | Door | `door_direction`, `door_distance`, `door_lip`, `door_speed`, `door_locked`. Inputs `Open`, `Close`, `Toggle`, `Stop`, `Reverse`, `Lock`, `Unlock`, `SetSpeed`, `GlowOn`, `GlowOff`, `ToggleGlow` ... See [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers). |
| `is_mover` | Mover | Moves or follows a [PathNode](https://github.com/ViciousSquid/Fio/wiki/PathNodes) chain. Inputs `Open`, `Close`, `SetPosition`, `FollowPath`, `MoveToPathNode` (go to a PathNode and stop there, as an elevator floor), `StopPath`, `GlowOn`, `GlowOff`, `ToggleGlow` ... |
| `is_physics` | prop_physics brush | Falls, is pushed and tumbles in Play, weighing as much as its size; it stays a brush to edit. |
| `is_gravity_volume` | Gravity volume | Invisible and not solid in Play; inside it the player, monsters and physics objects fall the way it says ([Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes)). |

A plain brush takes `Enable`, `Disable`, `Toggle` (solid or not), `Kill`, `Hide`, `Show`, `SetTint`, `ClearTint` and the three glow inputs.

### Clip and nodraw brushes

A brush whose every face is `tools/clip.jpg` is a **clip** brush; every face `tools/nodraw.jpg` makes a **nodraw** brush. Both are plain solid brushes, never drawn in Play, with only the `Hide` and `Show` inputs. A nodraw brush blocks light; a clip brush does not, and its **Blocks** checkboxes say whether it stops the player, physics props and monsters. Giving a brush that last face drops any behaviour, shader, colour or tint it had. See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures).

### Which kinds go together

`engine/brush_kinds.py` holds one rule for the editor, map load and Play. The Property editor and the 2D views refuse a change that breaks it, with a toast; a map saved with a broken combination is mended as it loads.

- A **gravity volume** is never a trigger, mover, door, prop_physics, water or fog, and has no shader, colour or tint.
- A **prop_physics** brush is never a trigger, mover, door, water or fog.
- A **trigger** is never water or fog and has no shader, colour or tint. It may still be a mover or a door.
- A brush becomes a **light volume** only while it has no behaviour.
- A **clip** or **nodraw** brush has no behaviour, shader, colour or tint, and never subtracts.
- A **curve** has no behaviour and no shader.

Taking a behaviour off gives the faces back the textures they had before a trigger or gravity volume retextured them (`plain_face_textures`).

## Where a brush is

A brush's `pos` is where it was authored and does not change in play; a moving door or mover is placed by the mover table, and code asks `engine.brush_placement.placement(brush)` for where it is now ([Physics](https://github.com/ViciousSquid/Fio/wiki/Physics)). A brush with a `brush_group` name is attached to the other members of its group: in Play the group's mover or door carries them ([Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)). I/O connections on a brush are stored in `io_connections` ([I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System)).

Tests: `tests/geometry/`, `tests/brush_model/`, `tests/curves/`.
