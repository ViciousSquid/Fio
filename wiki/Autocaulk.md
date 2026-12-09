> Applies to Fio 3.6.0.0.

# Autocaulk

**Tools > Autocaulk** applies the `tools/nodraw.jpg` texture to every box-brush face that can never be seen, so those faces are not drawn in Play. One undo step restores them. Implementation: `MainWindow.autocaulk` in `editor/main_window.py`.

<img src="https://github.com/user-attachments/assets/66298074-beee-4a41-b21f-5ff3f1ee2419" width="400">

## What it does

- Considers solid additive brushes: subtract brushes, triggers, fog volumes and gravity volumes are left out.
- A brush with a behaviour (trigger, mover, door, prop_physics, gravity volume) or a shader (Glass, Glow, Water, Fog) is never caulked: it may move, or be seen through. It still counts as cover, so it can hide the faces of brushes it touches.
- For each of a box brush's six faces, tests whether the face is covered by another brush (`_is_face_occluded`, a point sampled just outside the centre of the face); a covered face gets `tools/nodraw.jpg`. Faces that are already nodraw are skipped.
- **Angled (convex) brushes are never caulked**: the test samples a brush's axis-aligned faces, which an angled brush does not have.
- A brush caulked on every side becomes a **nodraw brush**: always a plain solid brush, never drawn in Play, and its colour is dropped ([Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures)).
- A toast reports how many faces were caulked.

## Why

A room made of six brushes has faces no player can see: the outsides of the walls, the top of the ceiling brush, the underside of the floor brush. A face textured `nodraw` is not drawn in Play (nor by the Android player, which does not load its texture). You can also apply nodraw by hand from the `tools` folder of the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser).

The tool textures live in `assets/editor_tools.fiopak`, under `assets/textures/tools`. Maps that name the old `nodraw.jpg` at the top of the textures folder are given `tools/nodraw.jpg` as they load (`engine/tool_textures.py`), and the next save writes the new name.

Caulked faces stay visible while editing. The `[Display] show_caulk` key in `settings.ini` has no effect.
