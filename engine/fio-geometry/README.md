# fio-geometry

The shapes a map is built of. A brush is a box or a convex solid cut by planes; a curve is a bent surface over a grid of
control points. This crate works out their corners, faces, texture mapping and collision shapes.

## Modules in `src/`

- `brush.rs`: a brush's solved shape, kept until the brush changes.
- `convex.rs`: the surface of a convex solid: faces, triangles, hulls and texture directions.
- `faces.rs`: the material of each face of a brush, read and written.
- `gravity.rs`: reads a gravity volume's direction, strength and blend time.
- `kernel.rs`: the core calculation from a set of planes to corners and faces.
- `kinds.rs`: what kind of brush one is, and which kinds exclude each other.
- `lib.rs`: lists the modules and explains the shape of a brush.
- `load.rs`: puts a brush's geometry in order as a map is loaded, old maps included.
- `patch.rs`: a curve's control points, its surface and its collision shape.
- `patch_corner.rs`: lines up a rounded corner's texture with the walls it joins.
- `patch_mesh.rs`: the triangles, normals and wires a curve is drawn with.
- `patch_seams.rs`: makes curves that touch meet without a crack.
- `patch_tools.rs`: makes and reshapes curves: presets, caps, thickening, bending.
- `placement.rs`: where a brush is and what space it covers, also while it moves.
- `planes.rs`: makes, moves, turns and scales sets of planes.
- `py.rs`: conversions between a brush record's values and numbers.
- `tool_textures.rs`: the tool textures (clip, nodraw, trigger), and the old names for them.
