# terrain

A map's ground: its height comes from a generator, a heightmap, sculpting and cuts. `../terrain.rs` answers how high the
ground is; here is what shapes it, colours it and prepares it for drawing.

## Modules

- `edit.rs`: the changes the Terrain Editor makes to a terrain's settings.
- `export.rs`: writes the ground as a heightmap picture.
- `frame.rs`: what drawing needs besides the ground's pieces, such as its sides and height range.
- `grass.rs`: where grass grows.
- `heightmap.rs`: reads heights from a stored heightmap.
- `look.rs`: colours, texture layers and grass settings.
- `mesh.rs`: the triangles of one piece of ground.
- `paint.rs`: the painted textures, stored in tiles.
- `parts.rs`: the points, edges and squares that the editor can drag up and down.
- `presets.json`: the ready-made landscapes and looks the Terrain Editor offers.
- `sculpt.rs`: the sculpting brushes, and storing what they did.
- `set.rs`: all terrains of a map, as collision asks them.
- `stack.rs`: a terrain's side walls, and terrains on top of others.
- `stamps.rs`: painted stamps, and painting them into the tiles.
- `style.rs`: options that change the shape, such as terraces and blocks.
- `table.rs`: which pieces of ground exist, how detailed, and which to build next.
- `weld.rs`: joins terrains that touch into one surface.
