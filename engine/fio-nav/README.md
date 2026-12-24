# fio-nav

Navigation: how a monster gets where it was told to go. A map may have a navigation file with meshes of nodes and links,
one for each size of body. This crate reads and writes it, finds routes, and helps to make it.

## Modules in `src/`

- `body.rs`: whether a body fits somewhere, and what it meets on a straight way.
- `doc.rs`: the meshes, nodes and links as the editor holds them.
- `file.rs`: finds, loads and saves a map's navigation file.
- `lib.rs`: lists the modules and explains the navigation file.
- `paths.rs`: patrols and movers' paths, read from the map.
- `record.rs`: leaves nodes and links behind whoever walks.
- `ride.rs`: where a mover stops, and how long a ride takes.
- `route.rs`: finds the best way over a mesh.
- `scene.rs`: the map as navigation sees it: walls, doors, movers and portals.
- `suggest.rs`: finds what could be better in a map's navigation, and mends it when asked.
