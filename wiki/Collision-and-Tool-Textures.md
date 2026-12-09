> Applies to Fio 3.6.0.0.

# Collision and Tool Textures

This page covers two things that decide what collides with what: the **tool textures** (clip, nodraw, trigger, gravity and GUI), which mark what a brush or face *is* rather than how it looks, and the **Simplified** collision of models, which makes a Prop collide as a few convex pieces instead of its triangles.

| Owner | File |
|---|---|
| Tool texture names, the pack, old names, opacity | `engine/tool_textures.py` |
| Which brush kinds exclude each other; clip and nodraw rules; `clip_filters` | `engine/brush_kinds.py` |
| Clip or nodraw on every face, or on one | `engine/brush_faces.py` (`is_clip`, `solid_tool_kind`, `is_nodraw_texture`) |
| The actors a trigger detects and a clip brush blocks | `engine/actor_filters.py` |
| Generating a Simplified shape from a model | `engine/collision_simplify.py` |
| A model's collision file and the brushes it is edited as | `engine/collision_file.py` |
| **Edit**, **Save** and **Discard** on a model's collision | `editor/collision_edit.py` |
| Building the collision Play uses | `engine/logic_collision.py`, `engine/spatial_grid.py` ([Spatial Grid](https://github.com/ViciousSquid/Fio/wiki/Spatial-Grid)) |

## Tool textures

| Name | Texture | What it marks |
|---|---|---|
| Clip | `tools/clip.jpg` (red, "Clip" in white) | On every face: a clip brush. Solid to the actors it blocks, never drawn in Play. |
| Nodraw | `tools/nodraw.jpg` | On one face: that face is not drawn in Play. On every face: a nodraw brush. |
| Trigger | `tools/trigger.jpg` | A trigger's faces. |
| Gravity | `tools/gravity.jpg` (white "Gravity" on purple) | A gravity volume's faces. |
| GUI | `tools/gui.png` | A GUI surface: unlike the others it is drawn, with the GUI the brush holds for that face shown over it (`gui_faces` on the brush). See [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor). |

They live under `assets/textures/tools/` inside `assets/editor_tools.fiopak`, which is read in place like any other pack. A face names one by its `tools/` name, for example `tools/clip.jpg`. `python tools/make_editor_tools_pack.py` rebuilds the pack: it draws the gravity and GUI textures and copies clip, nodraw and trigger from the pack as it is.

The **Asset Browser** never lists the trigger and gravity textures. A brush gets them when it becomes a trigger or a gravity volume, from its checkbox or menu, and the textures its faces had before come back when it stops being one (they are kept in the brush's `plain_face_textures`, which is saved with the map).

Clip, nodraw, trigger and gravity always tile at their natural size (one texel a world unit, whatever scale or fit the face says; the **Surface Inspector**'s Fit and scale leave them alone) and are never drawn in Play. For material maps, everything under `tools/` and `dev/` counts as a tool texture: flat values and no generated maps.

### Old names

Older maps name tool textures at the top of the textures folder (`nodraw.jpg`, `textures/clip.jpg`, `/assets/textures/nodraw.jpg`, any case or slash) and give a gravity volume the trigger texture. Every map is checked as it loads, in the editor and in the player, whatever its version (`tool_textures.migrate_brush`): those names become the `tools/` names, and a gravity volume's faces take `tools/gravity.jpg`, its earlier face textures kept in `plain_face_textures`. The next save writes the new names. Nothing else changes, and the map version does not. A texture of the same name in another folder is left alone.

## Nodraw on some faces

Nodraw is a face's own texture. Put it on one face with the **FACE** tool or the **Surface Inspector**, and only that face changes: it is not drawn in Play. The other faces keep their textures, and the brush is otherwise unchanged. It can still be tinted, have a shader, be a trigger, and so on.

**Tools > Autocaulk** puts nodraw on faces that are never visible. It never caulks a brush that has a behaviour or a shader, an angled brush, a subtractive brush, a trigger, fog or a gravity volume. A brush that ends up nodraw on every face becomes a nodraw brush (below). It is one undo step.

## Clip brushes and nodraw brushes

A brush with clip on every face is a **clip brush**; one with nodraw on every face is a **nodraw brush**. Apply the texture to the whole brush with the **Surface Inspector**, or one face at a time with **FACE**. Both are always a plain solid brush:

* They are not drawn in Play. In the editor's 3D view a clip brush is drawn see-through (see [Tool brush opacity](#tool-brush-opacity)). In the 2D views both are filled in their texture's colour and labelled `CLIP` or `NODRAW` (`COLLISION` for a piece of a model's collision).
* They cannot be tinted, have a shader, or be a trigger, gravity volume, light volume, mover, door or prop_physics. When the last face is textured, anything else the brush had is removed in the same undo step, and a toast says what went: "*name* is a clip brush now -- always solid, unseen in Play: dropped ...". A subtractive brush becomes additive. Asking for one of those afterwards is refused with "A clip or nodraw brush is always a plain solid brush: no behaviour, shader, colour or tint".
* Their only I/O inputs are **Hide** and **Show**. A hidden brush is not solid; shown, it is solid again.
* The Properties page has a **Clip** or **Nodraw** box that says what the brush is.

| | Clip | Nodraw |
|---|---|---|
| Player, monsters, physics props | solid to the actors it blocks (below) | solid |
| Bullets, projectiles, explosions | pass through | stopped |
| Line of sight (monsters) | not blocked | blocked |
| Light | not blocked (casts no shadow) | blocked |

A map saved with a clip or nodraw brush that is also something else is mended at load (`brush_kinds.sanitise`) and a warning is printed; it is never refused.

### Blocks

A clip brush's **Clip** box has **Blocks:** with **Player**, **Physics Props** and **Monsters**, all three ticked by default. A clip brush is solid only to the actors that are ticked. The map stores this as `clip_filters`, a list of `player`, `props` and `monsters`; with no `clip_filters` it blocks all three. A nodraw brush has no Blocks setting, because it blocks everything.

When the collision grid is built, each clip brush gets a runtime `_passes` mask of what goes through it: bullets, projectiles and sight always (`PASS_SHOTS` 8), plus `PASS_PLAYER` 1, `PASS_PROPS` 2 or `PASS_MONSTERS` 4 for each actor its Blocks leaves out. Every query of the grid can say which of these it is, so a player move ignores a clip brush that lets the player through.

### Trigger filters

Triggers use the same three activators: **Player**, **Physics Props** and **Monsters**. In `trigger_filters`, as in `clip_filters`, `props` means physics props (`prop_physics` and brushes made `prop_physics`). A plain Prop is scenery: it never moves, so it neither sets a trigger off nor meets a clip brush. When a map is read, `prop`, `prop_physics`, `physics`, `physics_props` and `physics props` are all read as `props`, `players` as `player` and `monster` as `monsters`; a list or a string of names separated by commas or spaces is accepted.

### Tool brush opacity

In the editor's 3D view, clip, trigger and gravity brushes are always drawn see-through, in every display mode, so you can see what is inside them. Set how opaque with **Tool Brush Opacity:** in **Settings > Editor > 3D View** (a slider, 0 to 100, default 30), or in `settings.ini`:

```ini
[Display]
ToolOpacity = 30
```

Write the key as `ToolOpacity`. Values outside 0 to 100 are clamped, and an unreadable one is the default. The setting has no effect in Play, where these brushes are never drawn.

## Simplified collision for models

A plain Prop's **Collision** is one of:

| Choice | Saves | Collides as |
|---|---|---|
| **Off** | `no_collision: true` | nothing; the player walks through |
| **AABB** | `collision_shape: "aabb"` | the box around its model |
| **Mesh** | `collision_shape: "mesh"` | its model's triangles |
| **Simplified** | `collision_shape: "simple"` | a few convex pieces fitted to its model |

Simplified is cheap and close to the model's shape, and does not catch on small details. A model added from the **Asset Browser** or the 2D view's **Add Model** starts Simplified. To make new models start as Mesh instead, set:

```ini
[Settings]
simplified_collision = False
```

Maps keep the shape they saved. A Prop record that names no shape is Mesh. A Prop shown as a sprite has no model, so it does not collide.

### prop_physics always collides as Simplified

Every `prop_physics` collides as its Simplified shape, whether it is new, converted from a Prop or loaded, whatever the map, a preset or a plugin saved (`engine/prop_entity.py`: `PROP_PHYSICS_COLLISION_SHAPE = 'simple'`, held by `physics_collision_shape`). Its Physics tab shows the **Collision Shape** row disabled at **Simplified**; **Show** and **Edit** still work on it. Two kinds of body are exempt: a brush made `prop_physics` (its own faces or box) and an explosion's shards (`is_debris`, which keep their tuned box). See [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics).

### Where the pieces come from

1. **The model's collision file**, when it has one (below).
2. **Generated** from the model (`engine/collision_simplify.py`), when the result is usable.
3. **The model's own triangles**, when neither is possible.

Generation cuts the model's bounds into a grid of `RESOLUTION` = 16 cells along its longest side and marks every cell a triangle passes through. It closes holes up to `CLOSE_CELLS` = 3 cells across within each slice (a railing's posts become a wall, a walkway open to the sky stays open), fills space the outside cannot reach (a barrel's inside), merges the solid cells into boxes, and pulls each exposed box face back to the model's surface. With more than `MAX_BOXES` = 48 boxes it tries a coarser grid (`FALLBACK_RESOLUTION` = 10); past that there is no simplified shape. A model whose own triangles are already fewer than the boxes would need has none either.

A generated shape that buries more than `BURY_LIMIT` = 2% of the model's walkable surface deeper than the player can step is not used (a staircase made of boxes would bury its treads): the Prop collides as its model's triangles until its collision is edited. The Collision tab's status line says which case applies:

| Line | Means |
|---|---|
| From its collision file: *n* piece(s). | the collision file |
| Generated: *n* box(es). | generated and used |
| Generated *n* box(es), but they would bury a floor or step: it collides as its model's own shape until edited. | generated, not used |
| No simpler shape: it collides as its model's own shape. | neither |

For a Prop whose choice is not Simplified, the line starts "Simplified would use:".

### Collision files

A model's collision file is `<model>.collision.json` beside the model (`catwalk_straight_160.obj` → `catwalk_straight_160.collision.json`). It stays loose on disk even when the model is in a `.fiopak`. The file belongs to the model, so every Prop that uses the model collides the same way. The pieces are in the model's own space, each one the corner points of a convex hull:

```json
{"version": 1, "model": "catwalk_straight_160.obj",
 "pieces": [{"points": [[x, y, z], ...]}, ...]}
```

### Show, Edit, Save, Discard

The **Collision** tab of a Prop, and the Physics tab of a `prop_physics`, have:

* **Show**: draws the selected model's collision in the 2D and 3D views as Play builds it: Simplified pieces in green outline, Mesh in cyan, AABB in yellow. Changing the choice redraws it at once. It is saved as `[Display] show_model_collision`.
* **Edit**: puts the model's collision into the scene as clip brushes, one per piece, where the Prop is. The pieces are the collision file's, else the generated ones (even ones Play would not use), else one box around the model. They are ordinary brushes marked `collision_of` with the Prop's id: move, resize, the gizmo, **Vertex**/**Edge**/**Face** modes, adding and deleting corners, cloning and deleting all work, with undo. A copy of a piece is a piece of the same Prop. While any pieces are in the scene, Play collides with them instead of the Prop. While editing, the button reads **Select Pieces**.
* **Save**: takes the pieces back into the model's space, writes the model's collision file and takes them out of the scene.
* **Discard**: takes the pieces out and writes nothing.

Edit, Save and Discard are each one undo step. A selected piece's Properties page has a **Collision** box ("A piece of the collision of *name* ...") with **Save**, **Discard** and **Select Model**.

Corner editing works on any brush, not only collision pieces: in **Vertex** mode **Delete** removes the selected corners and the brush becomes the hull of the corners left (a brush that would be left flat is kept as it was), and **Ctrl**+drag on an edge pulls a new corner out of it.
