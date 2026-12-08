# Collision: clip and nodraw brushes, simplified model collision

## Clip and nodraw

Clip (`clip.jpg`, red with "Clip" in white) and nodraw (`nodraw.jpg`) are
tool textures. What a brush does depends on whether a tool texture is on
**every** face of the brush or only on some faces.

### Nodraw on some faces

Nodraw is a face's own texture. Put it on one face with the FACE tool, or with
the Surface Inspector, and only that face changes. The other faces keep their
own textures, and each can be different. In Play the nodraw face is not drawn.
Otherwise the brush is unchanged: it can still be tinted, have a shader, be a
trigger, and so on. Autocaulk puts nodraw on hidden faces, but never on the
faces of a brush with a behaviour or a shader.

### A clip brush and a nodraw brush

A brush with clip on every face is a **clip brush**. Apply the texture by hand,
with the Surface Inspector's *Whole brush*, or one face at a time with FACE. A
brush with nodraw on every face is a **nodraw brush**. Both are always a plain
solid brush:

* They are invisible in Play. In the editor a clip brush is drawn
  see-through. In the 2D views both are filled in their texture's colour and
  labelled CLIP or NODRAW.
* They cannot be tinted, have a shader, or be a trigger, gravity volume,
  light volume, mover, door or physics brush. When the last face is
  textured, anything else the brush had is removed in the same undo step, and
  a toast says what was removed. A subtractive brush becomes additive.
* Their only IO inputs are **Hide** and **Show**. A hidden brush is not
  solid, and a shown brush is solid again.

| | Clip | Nodraw |
|---|---|---|
| Player, monsters, physics props | solid (see *Blocks* below) | solid |
| Bullets, projectiles, explosions | pass through | stopped |
| Line of sight (monsters) | not blocked | blocked |
| Light | not blocked (casts no shadow) | blocked |

**Blocks** is on a clip brush's Properties page: Player, Physics Props and
Monsters, all three by default. A clip brush is solid only to the actors that
are ticked. The map stores this as `clip_filters`, a list of `player`,
`props` and `monsters`. A nodraw brush has no Blocks setting, because it
blocks everything.

### Trigger filters

Triggers use the same three activators: **Player**, **Physics Props** and
**Monsters**. In `trigger_filters`, `props` means **physics props**
(`prop_physics`). Scenery Props never set a trigger off. In older maps,
`prop`, `prop_physics` and `physics` are read as `props`.

## Simplified collision for models

A Prop's **Collision** can be Off, AABB, Mesh or **Simplified**. Simplified
collides as a few convex pieces rather than the model's triangles: cheaper,
and it does not catch on small details. A prop_physics has the same choice
in its Physics tab. New Props start Simplified. To make Mesh the default,
set this in `settings.ini`:

```ini
[Physics]
simplified_collision = False
```

Maps keep the shape they saved.

### Collision files

The pieces come from the model's collision file when it has one:
`<model>.collision.json` beside the model (for example
`catwalk_straight_160.obj` → `catwalk_straight_160.collision.json`). The file
stays loose on disk even when the model is in a `.fiopak`. Without the file,
the pieces are generated from the model. The file belongs to the model, so
every Prop that uses the model collides the same way. The pieces are in the
model's own space, each one given as the corner points of a convex hull:

```json
{"version": 1, "model": "catwalk_straight_160.obj",
 "pieces": [{"points": [[x, y, z], ...]}, ...]}
```

### Seeing and editing it

* **Show** on the Collision tab draws the selected model's collision in the
  3D and 2D views, as Play builds it. Simplified is green, Mesh cyan and AABB
  yellow. Changing the combo updates the drawing straight away.
* **Edit** turns the pieces into clip brushes, placed where the Prop is. Edit
  them as you edit any brush, with undo:
  * **Vertex / Edge / Face modes:** drag a corner, an edge or a face.
  * **Delete** removes the selected corners. The brush becomes the hull of
    the corners left. A brush that would be left flat is kept as it was.
  * **Ctrl+drag on an edge** (Vertex mode) pulls a new corner out of the
    edge.
  * **The 3D gizmo** sits on the selected corners, edges or faces, and its
    Move handles move them.
  * Copy, clone or delete whole pieces. A copy of a piece is a piece of the
    same Prop.
* **Save** writes the pieces back to the model's collision file. **Discard**
  removes them and leaves the file as it was. Edit, Save and Discard are each
  one undo step.

Delete, Ctrl+drag and the component gizmo work on any brush, not only on
collision pieces.
