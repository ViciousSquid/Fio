> Applies to Fio 4.0.

# Surface Inspector and Texturing

Every face of a brush has its own texture and its own mapping: shift, scale and rotation. You put textures on faces with the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser) and **Face Mode**, and you adjust the mapping in the **Surface Inspector**.

## Texturing faces with Face Mode

The **FACE** button in the Asset Browser, or `F`, turns Face Mode on and off.

1. Select a texture in the Asset Browser.
2. Press **FACE**.
3. Click a face in the 3D view. It gets the selected texture, and the Surface Inspector opens on it.

In Face Mode:

- A click puts the texture on the face. A small mouse movement during the click (up to 12 pixels) still counts as a click.
- To move a face's plane, use **Select > Face Mode (geometry)** (`Shift+F`) and drag it.
- The face you are editing is orange in the 3D view, and the one under the cursor faintly white.
- **Esc** leaves Face Mode.

This texturing Face Mode is not **Select > Face Mode (geometry)**, which is for editing the brush's shape.

### Clip and nodraw faces

Applying a texture checks the brush. If every face is now the clip or nodraw tool texture, the brush becomes a plain solid clip or nodraw brush, and loses any behaviour, shader, colour, tint or subtraction it had. A toast says so, and it is part of the same undo step. See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures).

## Texture Lock

The padlock in the Asset Browser's Textures tab. It is on to begin with, and Fio remembers it.

- **On:** a brush's textures go with it. They move with the brush, and stretch as it is resized.
- **Off:** the textures keep their place in the world while you move or resize a brush. Making a wall longer shows more bricks, not wider ones.

Turning a brush always turns its textures with it. Curves and tool textures are not affected.

## Opening the Surface Inspector

Press `T` or `Shift+S`, or its button on the toolbar (the paintbrush), or use **Select > Surface Inspector…** or **View > Surface Inspector**. The same keys close it. It cannot be opened in Play.

When it opens, it edits the first of these that exists:

1. the face under the cursor,
2. the face you textured last,
3. the first face of the selected brush.

With none of these, it opens empty.

The inspector is a small window of its own; *in 4.0* it opens beside the 3D view. Closing it also leaves Face Mode and lets go of the face.

## The controls

### Texture and face

| Control | What it does |
|---|---|
| **Texture** | The texture on the face. |
| **Apply** | Puts the texture selected in the Asset Browser on the target faces. |
| **Copy** / **Paste** | *New in 4.0.* Copies a face's texture and mapping, and puts them on the target faces. |
| **Pick** | Turns Face Mode on, to choose a face by clicking it. |
| **Face** | The face being edited. Pick another face of the same brush here; cut faces of an angled brush are listed as `cut face N`. The face's size is shown beside it as `W x H`. |
| **Apply to** | **This face** (the default) or **Whole brush**: every face of every selected brush. Every control below follows this choice. |

Each face keeps its own mapping, so one side can be **Natural** while another is **Fit**.

### Value and Step

| Row | Range | Step (default) |
|---|---|---|
| **Horizontal shift** | -8192 to 8192 | 0.125 |
| **Vertical shift** | -8192 to 8192 | 0.125 |
| **Horizontal scale** | -64 to 64 | 0.5 |
| **Vertical scale** | -64 to 64 | 0.5 |
| **Rotate** | -360° to 360° | 45° on the arrows; no Step field |

The Step field beside each value sets how far its arrows move it.

### Fit, projection and flips

| Control | What it does |
|---|---|
| **Fit** with **W** and **H** | Stretches the texture so it repeats exactly W times across the face and H times up it (0.01 to 256, default 1). |
| **Natural** | One texel per world unit: the texture at its own size, neither stretched nor squashed. It stays on, so resizing the brush shows more texture instead of stretching it. Setting a scale by hand turns it off. |
| **Axial** | Goes back to a plain world-axis projection at natural size, dropping any rotation the face picked up when its brush was turned. |
| **Match Grid** | Snaps every value to its Step. |
| **Flip H** / **Flip V** | Mirrors the texture horizontally or vertically. |
| **Edit GUI...** | Lays out the interactive screen on a `tools/gui` face; see [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor). *In 4.0* this button is on the [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor)'s General tab. |

### Behaviour worth knowing

- A run of quick edits is one undo step. It ends after 600 ms without another edit.
- **Esc** backs out of Face Mode but never closes the panel.

## Keys

| Key | What it does |
|---|---|
| `T`, `Shift+S` | Open or close the Surface Inspector. |
| Arrow keys (inspector focused) | Nudge the shift by its Step: Left/Right horizontally, Up/Down vertically. |
| `Shift+Right`, `Shift+Up` (inspector focused) | Rotate the texture 90°, as `Page Up` does. |
| `Shift+Left`, `Shift+Down` (inspector focused) | Rotate the texture 90° the other way, as `Page Down` does. |
| `Page Up` / `Page Down` | Rotate textures 90°. With the inspector open on a face, its target faces turn. Otherwise, in Face Mode, the face under the cursor (or the last textured face) turns. Otherwise every face of the selected brush turns. |
| `Shift+5` | Fit, using the inspector's W and H: the inspector's face, or with none, every face of every selected brush. |

## How textures are stored

- A face of a box brush keeps its texture and mapping in the brush's per-side dicts (`uv_shift`, and the others, keyed by side).
- A face of an angled brush, whether a side or a cut face, keeps them on the plane that makes the face.
- Texture names are paths relative to `assets/textures`, folders included.
- When a texture's real size cannot be read, 128 x 128 is used, the same as the renderer, so **Natural** agrees with what is drawn.

The inspector edits the same record the renderer draws, so the two cannot disagree. See [Basic concept: Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes) and [Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps).

## Source

| Concern | Code (in Fio's source) |
|---|---|
| The panel, and its keys | `app/fio-app/src/surface_inspector_ui.rs` |
| A face's texture record | `editor/fio-editor/src/face_texture.rs` |
| The FACE button | `app/fio-app/src/asset_browser_ui.rs` |
