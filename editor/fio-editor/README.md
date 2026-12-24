# fio-editor

The editor without its windows. It owns the world while a map is edited, together with the selection, the undo history, the
grid and the clipboard. The program sends it commands and mouse gestures; every change goes through here, so every change
can be undone.

## Modules in `src/`

- `area.rs`: selects what a brush touches or holds.
- `arrange.rs`: Rotate 90°, Drop to Floor and Merge.
- `bot_links.rs`: joins a new Deathmatch bot node to the nodes near it.
- `bounds.rs`: every brush's bounds, kept up to date for drawing and picking.
- `clip.rs`: the clip tool, which cuts brushes along a line.
- `collision_edit.rs`: edits a model's collision as brushes.
- `command.rs`: the list of commands the program can send, and carrying them out.
- `component.rs`: moving the vertices, edges and faces of brushes.
- `convert.rs`: makes props and brushes physics objects, and back.
- `csg.rs`: Subtract, Hollow and Room.
- `curve_bend.rs`: bends a curve round a circle.
- `curves.rs`: makes and edits curves.
- `decal_edit.rs`: places, turns, moves and resizes decals.
- `delta.rs`: the smallest record of a change to one object, for undo.
- `editor.rs`: the editor itself: the world, the selection, the clipboard and undo steps.
- `face_texture.rs`: how a texture lies on a face: fit, align, turn, flip.
- `flames.rs`: adds or removes the fires an explosion leaves behind.
- `gesture.rs`: turns presses, drags and releases in the views into edits.
- `gizmo.rs`: the handles in the 3D view that move, turn and scale the selection.
- `grid.rs`: the grid, and the axes of the three 2D views.
- `gui_edit.rs`: writes the GUI Editor's changes into the map.
- `handles.rs`: the handles in the 2D views: resizing, scaling, light volumes, connections.
- `history.rs`: undo and redo.
- `io_edit.rs`: adds, changes and removes an object's connections.
- `level_delta.rs`: the smallest record of a change to the map's own settings, such as terrain.
- `lib.rs`: lists the modules.
- `link.rs`: connects two objects by dragging, and finds the links there are.
- `make.rs`: makes light volumes, gravity volumes and portal pairs from the right-click menu.
- `marks.rs`: what an entity looks like in the views, and whether the pointer is on it.
- `navigation.rs`: edits navigation meshes.
- `paths.rs`: shows and edits patrols and movers' paths.
- `pick.rs`: which object or face is under the pointer.
- `placement.rs`: finds a free place for a new object.
- `pynum.rs`: arithmetic that keeps whole numbers and decimals apart, as map files do.
- `rotate.rs`: the free-rotate tool.
- `temporary.rs`: the Cutscene Wizard's actors, which stand in the map but are never saved.
- `texture_lock.rs`: whether textures move with a brush or stay where they are.
