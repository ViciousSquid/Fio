> Applies to Fio 4.0.

# Basic concept: Brushes

A **brush** is a convex solid: the building block of walls, floors, doors and volumes. In a map it is a record in `brushes`. The code is in `engine/fio-geometry/src`: `brush.rs` and `convex.rs` (shape), `faces.rs` (materials), `placement.rs` (where it is), `kinds.rs` (which kinds a brush can be at once).

## Forms

- **Box**: `pos` (centre) and `size`. Its six faces are named `north`, `south`, `east`, `west`, `top`, `down`, and each face's material is kept per tag (`textures`, `uv_scale`, `uv_shift`, `uv_angle`, `uv_natural`).
- **Angled (convex)**: a box that has been clipped, rotated or had its vertices moved gains `geometry.planes`. The planes are in the **brush's own frame, centred on `pos`**, and each plane carries its face's whole material record (`texture`, scale, shift, angle, `uv_u` / `uv_v`). The per-tag copies are dropped, and `size` is a derived copy of the shape's bounds. This is map version 5; older maps stored world-space planes and are converted on load.
- **Curve**: a brush carrying a `patch` block (a grid of Bezier control points). Its box is derived from the control points. A curve is a surface only: it has a material, a colour, **Collision** on or off and **Lock**, and no behaviour or shader. See [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves).


## Editing

- **Brush tool** (2 or Shift+B): drag in a 2D view to draw. A plain click starts a new brush even on top of one; Shift+click selects.
- **Move** by dragging; arrow keys nudge by a grid step. **Resize** by dragging one of the eight handles, or a side. `G`, `[` and `]` control the grid.
- **Clip** (X): cut a brush with a plane; Enter keeps one side, Shift+Enter both.
- **Component modes** (3, 4, 5 or Shift+V, Shift+E, Shift+F, or Q to step): move vertices, edges and faces. The result stays convex.
- **Subtract**: cuts the selected brush out of the brushes it overlaps (CSG). A brush with `operation: "subtract"` carves the others.
- **Room** turns the selected brush into six walls of the thickness you choose and hangs lights from the ceiling; **Hollow** (also on the brush's right-click menu) makes the same shell without lights.
- **Select Inside** (right-click menu) selects what is in the brush's box, and the brush goes. Draw a box round a room, for example, to take hold of all of it.
- **Swap these...** (right-click menu) makes a [LogicSwap](https://github.com/ViciousSquid/Fio/wiki/LogicSwap) of what is selected: two or more looks of a place that change over in Play.
- Put brushes in a [section](https://github.com/ViciousSquid/Fio/wiki/Sections) to switch a whole part of the map on or off.
- **Textures** per face from the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser), adjusted in the Surface Inspector ([Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing)). `tools/nodraw.jpg` hides a face in Play ([Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk)).
- Hide (H), lock and tag brushes from the [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy), and attach them to one another with [Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups).
- Right-click a selected brush in a 2D view to make it a curve (**Cylinder**, **Bevel**, **Mesh** and more) or **Convert To:** a **Light Volume** (a light that lights exactly its box, which replaces the brush; see [Light Volumes and Cookies](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies)), a **Terrain** covering its footprint, or a **Prop Physics** brush. (**Gravity Volume** is dimmed there: tick **Gravity** in the Property editor.)

## Look

| Key | Meaning |
| --- | --- |
| `shader` | `<None>`, `Glass`, `Glow`, `Water` or `Fog`, chosen in the Property editor's General tab. Water and Fog brushes are not solid; water is swimmable and has [a page of its own](https://github.com/ViciousSquid/Fio/wiki/Water), as has [fog](https://github.com/ViciousSquid/Fio/wiki/Fog). Each shader has its own settings on the Shader tab |
| `colour` | The brush's colour (Appearance tab). It tints the brush's textures; the default grey, which **Reset** gives, leaves them as they are. The console's `tint` command writes the legacy `tint` override |
| `is_water`, `is_fog` | Legacy flags from older maps, still read: a brush is water if it has `is_water`, the Water shader, or a water texture on a face, and fog if it has `is_fog` or the Fog shader |

## Brush entities

Flags on the record give a brush a behaviour ([Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor)):

| Flag | Becomes | Notes |
| --- | --- | --- |
| `is_trigger` | Trigger volume | Not solid, never drawn in Play. `trigger_type`, `trigger_activation` (`touch` / `use`). Outputs `OnTrigger`, `OnStartTouch`, `OnEndTouch`, `OnTeleport`. |
| `is_door` | Door | `door_direction`, `door_distance`, `door_lip`, `door_speed`, `door_locked`. Inputs `Open`, `Close`, `Toggle`, `Stop`, `Reverse`, `Lock`, `Unlock`, `SetSpeed`, `GlowOn`, `GlowOff`, `ToggleGlow` ... See [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers). |
| `is_mover` | Mover | Moves or follows a [PathNode](https://github.com/ViciousSquid/Fio/wiki/PathNodes) chain. Inputs `Open`, `Close`, `SetPosition`, `FollowPath`, `MoveToPathNode` (go to a PathNode and stop there, as an elevator floor), `StopPath`, `GlowOn`, `GlowOff`, `ToggleGlow` ... |
| `is_physics` | prop_physics brush | Falls, is pushed and tumbles in Play, weighing as much as its size; it stays a brush to edit. *In 4.0* it can be carried. |
| `is_gravity_volume` | Gravity volume | Invisible and not solid in Play; inside it the player, monsters and physics objects fall the way it says ([Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes)). |

A plain brush takes `Enable`, `Disable`, `Toggle` (solid or not), `Kill`, `Hide`, `Show`, `SetTint`, `ClearTint` and the three glow inputs.

A face with the `tools/mirror.jpg` texture is a [mirror](https://github.com/ViciousSquid/Fio/wiki/Mirrors) (*new in 4.0*), whatever the brush is.

### Clip and nodraw brushes

A brush whose every face is `tools/clip.jpg` is a **clip** brush; every face `tools/nodraw.jpg` makes a **nodraw** brush. Both are plain solid brushes, never drawn in Play, with only the `Hide` and `Show` inputs. A nodraw brush blocks light; a clip brush does not, and its **Blocks** checkboxes say whether it stops the player, physics props and monsters. Giving a brush that last face drops any behaviour, shader, colour or tint it had. See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures).

### Which kinds go together

One rule holds for the editor, map load and Play. The Property editor and the 2D views refuse a change that breaks it, with a toast; a map saved with a broken combination is mended as it loads.

- A **gravity volume** is never a trigger, mover, door, prop_physics, water or fog, and has no shader, colour or tint.
- A **prop_physics** brush is never a trigger, mover, door, water or fog.
- A **trigger** is never water or fog and has no shader, colour or tint. It may still be a mover or a door.
- A brush becomes a **light volume** only while it has no behaviour.
- A **clip** or **nodraw** brush has no behaviour, shader, colour or tint, and never subtracts.
- A **curve** has no behaviour and no shader.

Taking a behaviour off gives the faces back the textures they had before a trigger or gravity volume retextured them (`plain_face_textures`).

## Where a brush is

A brush's `pos` is where it was authored and does not change in play, wherever a door or mover has carried it. A brush with a `brush_group` name is attached to the other members of its group: in Play the group's mover or door carries them ([Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)). I/O connections on a brush are stored in `io_connections` ([I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System)).
