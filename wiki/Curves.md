> Applies to Fio 3.6.0.0.

# Curves

A curve is a curved surface: a quadratic Bezier patch, the way Quake III and Doom 3 make them. Pipes, arches, rounded corners, domes and curved walls are curves. A curve is a brush with a `patch` block; the block is its authored data, and everything else about it (its bounds, its collision, its render mesh) is derived from that block.

| Owner | File |
|---|---|
| The patch block, evaluation, tessellation, collision mesh | `engine/patch_geometry.py` |
| Shapes, Cap, Thicken, Bend, Transpose, Redisperse (after GtkRadiant's `pmesh.cpp`) | `engine/patch_tools.py` |
| Curves that touch along an edge | `engine/patch_seams.py` |
| Match Corner Texture | `engine/patch_corner_tex.py` |
| The editor's curve commands | `editor/curve_commands.py` (mixed into `MainWindow`) |
| The **Curves** panel | `editor/curves_panel.py` |
| The **Curve** menu | `editor/ui.py` (`_build_curve_menu`) |
| Collision built from curves | `engine/logic_collision.py` (`build_curve_collision_brushes`), `engine/physics/rigid.py` (`curve_contacts`) |

## How a curve is made of sections

The control points form a grid of `width` columns and `height` rows, each odd and from `MIN_POINTS` = 3 to `MAX_POINTS` = 31. The grid is a row of 3 x 3 quadratic sections that share their edge rows and columns, so the surface is continuous and adding a section adds two rows or two columns. A 9 x 3 grid is four sections across and one down.

Each section is drawn with a fixed number of subdivisions each way (`DEFAULT_SUBDIVISIONS` = 8, from 1 to 32). There is no level of detail: a curve is drawn the same at any distance.

A curve is **one-sided**: it shows the side its normals face, and **Invert** shows the other side.

## Making a curve

| Where | What |
|---|---|
| The **Curves** button on the tool strip ("Make and edit curved surfaces (patches)") | Opens the **Curves** panel. |
| **Curve** menu | Every shape (below), **Simple Patch Mesh...**, and the editing commands. |
| A brush's right-click menu in a 2D view | **Cylinder**, **Bevel** and **Mesh** at the top of the menu. The brush is replaced by the curve, as one undo step. |
| The panel's **Type** group | **Cylinder**, **Bevel** and **Mesh** buttons. |

With one plain brush selected, a shape fills the brush's box and replaces it (GtkRadiant's `Patch_BrushToMesh`), taking the brush's first face texture, its name and its colour or tint; the toast says "*Shape* made from the brush". With no brush selected, the shape is made in a 128-unit box ahead of the camera ("Added *Shape*"); a flat **Mesh** made that way lies 16 units above the floor, facing up. A new curve without a brush to take a texture from uses `default.png`.

The shapes on the **Curve** menu are **Cylinder**, **Dense Cylinder**, **Very Dense Cylinder**, **Square Cylinder**, **End Cap**, **Bevel**, **Square End Cap**, **Square Bevel**, **Cone**, **Sphere**, **Dome**, **Arch** and **Curved Wall**. Cylinders have 4, 8 or 12 sections round. A **Bevel** is a quarter turn across the box from one edge to the opposite one, which rounds off a room's corner; rotate or invert it to suit. **Simple Patch Mesh...** asks for a width and a height (odd, 3 to 31) and makes a flat grid across the top of the selected brush, or ahead of the camera.

How the brush right-click menu offers the three shapes is `[Editor] curve_convert_menu` in `settings.ini`: `buttons` (the default: three small icon buttons in a row), `items` (a **Make Cylinder** / **Make Bevel** / **Make Mesh** item each) or `icon_items` (the same with icons). A locked brush is not offered them.

Every shape is made with **Collision** on.

## The Curves panel

The panel opens over the Properties pane, like the Terrain Editor; its top-left button floats it in a window of its own, and **Close** closes it. There is only ever one. It edits the primary selection when that is a curve ("Editing *name*."), and otherwise says "Select a curve to edit it, or create one below. Select a brush first to make the shape fill it." Every change is one undo step.

| Group | Controls |
|---|---|
| **Type** | **Cylinder**, **Bevel**, **Mesh** (a 3 x 3 grid). The **Curve** menu has the other shapes. |
| **Bend** | **Angle:** (a slider from -180 to 180 and a box from -360 to 360 degrees), **Circle radius:**, **Position along:**, **Side:** (**This side** / **Other side**), **Apply (Enter)** and **Cancel (Esc)**. Live only while Bend mode is on (below). |
| **Control Points** | **Grid Size:** (columns x rows and sections), **Row:** and **Column:** to choose one control point, its **X:**, **Y:** and **Z:**, and **Edit Points in Views (Vertex mode)** (key `3`) to drag the points in the 2D and 3D views. |
| **Patch Settings** | **Horizontal:** and **Vertical:** subdivisions per section (1 to 32), **Collision**, **Cap Texture (flat)**. |
| **Operations** | **Thicken... (Ctrl+T)**, **Transpose (Ctrl+Shift+M)**, and **Redisperse** with **Rows**, **Columns**, **Rows (Intermediate)** or **Columns (Intermediate)**. |

## Editing a curve

### The Curve menu and keys

| Command | Key | What it does |
|---|---|---|
| **Curves Panel...** | | Opens the panel. |
| **Insert > Insert (2) Columns** / **Insert (2) Rows** | `Ctrl+Shift+Num++` / `Ctrl+Num++` | Two columns or rows at the start. |
| **Insert > Add (2) Columns** / **Add (2) Rows** | | Two at the end: the last section split in two. |
| **Delete > First (2) Columns** / **First (2) Rows** | | Removes the first two. |
| **Delete > Last (2) Columns** / **Last (2) Rows** | `Ctrl+Shift+Num+-` / `Ctrl+Num+-` | Removes the last two. |
| **Invert** | `Ctrl+I` | Shows the curve's other side. |
| **Matrix > Transpose** | `Ctrl+Shift+M` | Rows become columns. |
| **Matrix > Redisperse > Rows** / **Columns** / **Rows (Intermediate)** / **Columns (Intermediate)** | `Ctrl+E` (Rows) | Spaces the control points evenly. |
| **Matrix > Space Columns Evenly** / **Space Rows Evenly** | | Evens out the columns or rows along the surface, keeping its shape (useful after **Add (2) Columns** crowds the split section's points). |
| **Cap Selection** | `Shift+C` | Caps the curve (below). |
| **Cap Texture (flat)** | `Ctrl+Shift+N` | Lays the texture flat across the surface, as on a cap, instead of along it. Toggles. |
| **Match Corner Texture** | `Shift+6` | Each selected Bevel takes the texture of the corner it sits in, with the walls' scale and alignment continued across it from wall to wall. Both ends of the bevel must rest on walls showing the same texture. |
| **Thicken...** | `Ctrl+T` | Gives the curve a thickness (below). |
| **Bend Mode** | `B` | Bends the curve round a circle (below). |

`Ctrl+I` and `Ctrl+T` are the **Select** menu's **Select Inside** and **Select Touching**; with only curves selected they invert and thicken instead.

### Right-click

Right-clicking a curve in a 2D view, in the Scene Hierarchy, or with a quick right-click in the 3D view gives **Add Column**, **Add Row**, **Space Columns Evenly**, **Space Rows Evenly** (with at least five columns or rows), **Bend**, **Invert** and **Cap**. The Scene Hierarchy lists curves in a **Curves** section of their own; an unnamed one is shown as **Curve** *n*.

### Properties

A curve's Properties page has only **Collision** and **Lock**. Ticking **Collision** with several curves selected sets it for all of them.

### Cap

**Cap Selection** makes new curves that close the curve's ends, grouped with it. A closed edge (a cylinder's end) gets a flat cap; an edge drawn to a point (a dome's or sphere's pole) needs none. A curve with no closed edge asks which cap: **Bevel**, **End Cap**, **Inverted Bevel** or **Inverted End Cap**. A bevel cap fits a curve three points across and an end cap one five across; **Transpose** turns a curve's rows into columns if it is the wrong way round. Caps face out of the curve when it shows its outside, and in when it shows its inside. They use **Cap Texture (flat)**.

### Thicken

**Thicken...** opens **Thicken Curve**:

| Field | Default | Meaning |
|---|---|---|
| **Amount:** | 8 | How far behind the visible side the copy goes (-1024 to 1024; negative: in front) |
| **Seams** | on | Close the open edges between the curve and its copy with strips |
| **Group the result** | on | Group the curve and what was made |

The copy faces the other way and takes the curve's material, colour, subdivisions and Collision.

### Bend

**Bend Mode** (`B`, or **Bend** on the right-click menu) is a pipe bender: the curve wraps round a circle and stays round, with sections added round the arc. Drag the green handle in a 2D view to wrap it; drag the circle to move it.

| Key | Effect |
|---|---|
| `Enter` | Keep the bend |
| `Esc` | Put the curve back |
| `Left` / `Right` | Turn 5 degrees less or more (1 with `Shift`) |
| `Up` / `Down` | Make the circle one grid step bigger or smaller (also the mouse wheel over it in a 2D view) |
| `Tab` | Put the circle on the curve's other side |

The circle's radius is a whole number of grid steps, or a half, quarter or eighth of one for the tightest bends, so a smaller grid gives smaller circles. The whole bend is one undo step.

Caps and seam strips are made with **Collision** off; tick it on them if they must be solid.

## Texturing

Every plane of a curve carries the curve's one material, so the **Surface Inspector** and Fio's other texture tools apply to a curve as they do to a brush. A curve has one face, keyed `curve`, which is its whole surface. A curve may have a colour or tint, like any brush.

## Seams between curves

Curves that touch along a whole edge (a boundary row or column of one has the same control points as a boundary row or column of the other, within 0.001 units) stay separate patches but meet without a crack or a shading seam (`engine/patch_seams.py`):

* **Subdivisions.** The subdivisions along shared edges are linked, through chains of curves, and every linked set takes the finest of them, so there is no T-junction.
* **Normals.** Where the two surfaces join smoothly (their visible normals within `SMOOTH_DEGREES` = 30 degrees), the edge vertex takes the normalised sum of the normals of every curve meeting there. A sharper join is a crease and stays hard.

A curve that touches nothing has no seam. The seam is runtime data (`_seam`) and is never saved.

## Collision

A curve's own brush is never part of the solid world. Its planes are only the box of its control points, which holds the surface and gives the curve its bounds for picking, culling, the render table and Big World's cell index.

With **Collision** on, a rough triangle mesh of the surface collides: each section at `COLLISION_SUBDIVISIONS` = 4 each way (fewer if the curve is drawn coarser), and one panel along any direction the surface runs straight. An arch's opening stays open. The mesh is filed like a Prop's **Mesh** collision, so the player, monsters, physics bodies, shots, bots, the [Spatial Grid](https://github.com/ViciousSquid/Fio/wiki/Spatial-Grid) and the `showcollision` console command take it as they take a model's. A hidden curve does not collide.

For Soma bodies a curve is a surface, not a solid: it has two sides and no inside. A body that reaches or crosses it is pushed back out to the side its centre is on. See [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics).

With **Collision** off a curve is only seen.

## What a curve cannot be

A curve is only a surface. It is never a trigger, mover, door, prop_physics, gravity volume or light volume, and it has no shader. Asking for one is refused with "A curve is a surface: it cannot have a behaviour or a shader". A map that saved a curve with any of these has them removed at load, with a warning.

## How curves save

A curve is saved in the map's `brushes` like any brush, with its `patch` block:

```json
"patch": {
    "width": 9, "height": 3,
    "points": [[x, y, z], ...],
    "subdivisions": [8, 8],
    "solid": true,
    "inverted": false,
    "cap_texture": false,
    "preset": "cylinder"
}
```

The points are row-major, in the brush's own frame (relative to `pos`). `preset` names what made the curve and is informational. The brush's `geometry.planes` are derived from the block. When a map loads, the block is checked: a malformed one (wrong sizes, a point count that does not match, non-finite numbers) is dropped and the brush stays the convex brush its planes describe; a missing plane set is derived again; a curve whose id is not a UUID is given a new one. See [Map format (.json)](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json)).
