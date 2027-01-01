# Collision: clip and nodraw brushes, simplified model collision

## Clip and nodraw

Clip (`tools/clip.jpg`, red with "Clip" in white) and nodraw
(`tools/nodraw.jpg`) are tool textures. What a brush does depends on whether
a tool texture is on **every** face of the brush or only on some faces.

### Where the tool textures live

The four tool textures are `tools/clip.jpg`, `tools/nodraw.jpg`,
`tools/trigger.jpg` and `tools/gravity.jpg`, under `assets/textures/tools/`
inside `assets/editor_tools.fiopak` (read in place like any other pack). There
are no loose `assets/textures/clip.jpg`, `nodraw.jpg` or `trigger.jpg` any
more.

The asset browser lists clip and nodraw. It never lists the trigger and
gravity textures: a brush gets them automatically when it becomes a trigger
or a gravity volume, and its earlier textures come back when it stops being
one.

Tool textures always tile at their natural size and are never drawn in Play.
For material maps, everything under `tools/` and `dev/` counts as a tool
texture, so it gets flat values and no generated maps.

### Old maps

Older maps name tool textures at the top of the textures folder, for example
`nodraw.jpg`, `textures/clip.jpg` or `/assets/textures/nodraw.jpg`, and give
a gravity volume the trigger texture. Every map is checked as it loads, in
the editor and in Play, whatever its version. Those names become the `tools/`
names, and a gravity volume's faces take `tools/gravity.jpg`. The next save
writes the new names. Nothing else changes, and the map version stays 5.

### Nodraw on some faces

Nodraw is a face's own texture. Put it on one face with the FACE tool, or with
the Surface Inspector, and only that face changes. The other faces keep their
own textures, and each can be different. In Play the nodraw face is not drawn.
Otherwise the brush is unchanged: it can still be tinted, have a shader, be a
trigger, and so on. Autocaulk puts nodraw on hidden faces, but never on the
faces of a brush with a behaviour or a shader.

A brush of one plain colour keeps its colour on the other faces when one of
them gets nodraw.

### Autocaulk

Tools > Autocaulk... (`fio_editor::autocaulk`) gives nodraw to every face that
no place inside the map touches. The rules, and why each is there, are at the
top of `autocaulk/mod.rs`; each has a map in `tests/autocaulk.rs`. Steps 1 to 3
are a crate of the engine, `fio-inside` (`flood`), because navigation asks the
same question: `fio_inside::Inside::of(walls, at, things)` says of any point
whether it is inside the map, and `fio_nav::missed` leaves out the floors that
are not. It uses a coarser grid for the ball (`ball::QUICK`), which takes about
a quarter of the time.

1. `cells` cuts the space between the brushes into convex cells, exactly, with
   the openings between them.
2. `ball` says what is outside for certain: where a ball 220 units wide gets
   to, rolled round the map on a grid. The inside begins at the Player Starts,
   portals, cameras and navigation nodes.
3. `Space::part` lets both spread by the widest opening first, so they meet
   where it is narrowest. No map has to be closed. A flat cell (the slit over
   a wall) is as narrow as it is flat, and can belong to both.
4. Only a brush that is always there and is not seen through is a wall. Clip,
   glass, water, fog, movers, doors, textures with holes, and what a wire can
   hide are not. They keep their faces.
5. `sight` checks it with rays, apart from the cells: from places all over the
   inside, at every height, at each face that went and through every gap. A
   face that is seen gets its texture back. `stare` looks the other way, from
   each face through the openings it has a straight way to, and asks whether
   somebody can be at the end. Half of its looks start near the border of the
   face: a strip seen through a slit is mostly there. It goes on until two whole
   rounds find nothing.

`picture` is the shape in the window: a column is inside when any of it is. It
takes part in deciding. A face with nothing of the inside over, under or
before it goes by the picture alone; the cells settle the rest; what the two
disagree about goes for now and is looked at from more places.

In a map that is not closed, everywhere a player walks, jumps or falls to from
the start is inside too (`stand`): a stair onto a roof and a drop from it lead
round the outside, and what is seen from there stays. A body stays up with its
middle past the edge, so the check looks from there, too: down the side of a
ledge.

A map without walls (DevTest is one) is open to the sky: all over its floor is
inside, and a face to the void goes only if all of the inside is behind it. So
the underside of a platform may go, and somebody who falls off it could see
that. Its sides stay: they are seen from its edge.

A face that has nodraw or caulk already is judged by the same rules. One that
looks at the inside gets the texture most of its brush has
(`Editor::caulk_job_with`; a tick in the window). One that looks into the void
but is seen through an opening, and a brush with nodraw all over, stay as they
are and are only counted. Because old and new nodraw go by the same rules, a
second run changes nothing.

Tests: `tests/autocaulk.rs` has a map for each rule. `tests/autocaulk_made_maps.rs`
makes maps with the procedural generator and compares the result with an answer
key of its own that shares no code with Autocaulk; `FROM=5000 MANY=500 cargo
test --release -p fio-editor --test autocaulk_made_maps five_hundred --
--ignored --nocapture` runs many. For a face that is hidden and seen it says
how much of a pixel it fills at the most. What the check cannot promise is a line of
sight through a very thin slit in a large map: it is found by trying, not
proven.

#### Collision clip brushes

An optional step (`autocaulk/clip.rs`, `Editor::clip_job`, off by default). It,
hiding faces and the lamps (`autocaulk/lamps.rs`) can each be done without the
others: a tick each on the first page of the window (`autocaulk_ui.rs`).
Small brushes that stand close together get one plain clip brush over them, and
`no_collision`. It is an undo step of its own.

- Shots pass a clip brush, so only small brushes lose their collision: a lump
  no larger than a block of 64 units, or something long and thin.
- A clip brush takes at most 4 units of the room of a player's body, and at
  most 12 of a small flyer's, and only where twice as much is to spare.
- None is made over what a player stands on, or near a pickup, start, door,
  mover, trigger or water.
- At the end every place a player walks, jumps or falls to is walked to again.
  A clip brush near one that is lost or new is dropped.
- Not covered: curved patches, models, ramps over stairs. Lifts are not ridden.

All of it is one undo step, and the same map gives the same result.

Autocaulk uses nodraw and not caulk: nodraw is drawn in the editor, so a
mistake is seen there. Shadows do not change, because a brush casts the shadow
of its whole solid whatever its faces have. The one thing that reads nodraw is
the bounced light of the console option `radiosity` (off by default): a nodraw
face reflects none.

`fio-app --autocaulk in.json out.json` does it without a window; `--clip` adds
the clip brushes.

### A clip brush and a nodraw brush

A brush with clip on every face is a **clip brush**. Apply the texture by hand,
with the Surface Inspector's *Whole brush*, or one face at a time with FACE. A
brush with nodraw on every face is a **nodraw brush**. Both are always a plain
solid brush:

* They are invisible in Play. In the editor a clip brush is drawn
  semi-opaque (see *Tool brush opacity* below). In the 2D views both are
  filled in their texture's colour and labelled CLIP or NODRAW.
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

### Tool brush opacity

In the editor's 3D view, clip, trigger and gravity brushes are always drawn
semi-opaque, in every display mode, so you can see what is inside them. Set
how opaque with **Tool Brush Opacity** in Settings (0-100%, default 30%), or
in `settings.ini`:

```ini
[Display]
ToolOpacity = 30
```

The key is case-sensitive: write `ToolOpacity`. The setting has no effect in
Play, where these brushes are never drawn.

## Simplified collision for models

A Prop's **Collision** can be Off, AABB, Mesh or **Simplified**. Simplified
collides as a few convex pieces rather than the model's triangles: cheaper,
and it does not catch on small details. A prop_physics always collides as
its Simplified shape (its Collision row shows it, greyed). New Props start
Simplified. To make Mesh the default for Props, set this in `settings.ini`:

```ini
[Settings]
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
