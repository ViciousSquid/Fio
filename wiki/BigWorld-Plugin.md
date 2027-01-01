> Applies to Fio 4.0.

# Big World

**Big World** lets one map hold a very large world while only the region around the player is active and simulated. *In 4.0* it is part of the engine (`engine/fio-sim/src/streaming.rs`); in 3.6 it was a plugin. It costs nothing on maps that do not opt in. An example is `Office_1970s`, in `assets/theme_1970s.fiopak`: open it from the Asset Browser's **Maps** tab.

## Opting in

Right-click a 2D view and choose **BigWorld**, the first of the objects there. That entity (`bigworldsettings`) is the switch: the map is a big world while it has one, and a map without one costs nothing extra. A map has one at most.

| Property | Default | Meaning |
| --- | --- | --- |
| `enabled` | true | Master switch. |
| `activation_radius` | 2048 | Cells within this distance of the player become resident. |
| `deactivation_radius` | 2304 | Cells beyond this are released; the gap is the hysteresis that stops thrashing at a boundary. |
| `sim_near_radius` | 1024 | Inside this, simulation is full. |
| `editor_streaming` | true | Fio 3.6's: stream cells around the 3D camera while editing. In 4.0 this is **View > Camera > Editor > Streaming**. |
| `show_cell_debug` | false | Shows the debug panel (counts, and what is on disk) and a small map of the cells round the player, in Play. |
| `terrain_stream`, `terrain_stream_radius`, `terrain_fill`, `terrain_infinite` | false, 0, false, false | Terrain streaming and procedural terrain. |
| `keep_in_memory` | false | *New in 4.0.* **Keep Whole World In Memory In Play**: turns disk streaming off for this map (see below). |
| `disk_streaming` | false | Fio 3.6's switch for its experimental version. 4.0 does not read it. |

## How it works

- **Cells** are 512 x 512 world units on X/Z, the same as the engine's [spatial grid](https://github.com/ViciousSquid/Fio/wiki/Spatial-Grid).
- **Residency** follows the player (not the camera), in a circular region, and is worked out again only when the player crosses a cell boundary. An object spanning several cells is reference-counted by UUID.
- **Parking**: brushes, entities and lights of non-resident cells are parked, so the rest of the engine skips them.
- **Tiers**: near (full simulation), active, distant (reduced) and dormant (outside the active region). The monster AI and the mover table read an object's tier; a parked mover sleeps with its I/O still live and catches up on demand.
- **Moving things**: a physics body that crosses a cell's edge is filed again, so a barrel rolling out of the live region is parked with the cell it rolled into. Things made during Play are not filed into cells yet.
- **View distance**: Play draws no further than the activation radius, whatever **Cull Dist** says ([Fog](https://github.com/ViciousSquid/Fio/wiki/Fog)).
- **Persistent entities** can stay active wherever the player is.
- **Persistence**: per-cell gameplay deltas, integrated with normal [save games](https://github.com/ViciousSquid/Fio/wiki/Save-Games) (the `delta` save mode).

## Disk streaming

*New in 4.0*, and on by default in Play on every Big World map. What is parked far from the player leaves memory for a file, and is read back before the player gets near it. Play is the same as with everything in memory, tick for tick.

- **What leaves:** plain brushes, lights and monsters more than about 1,000 units beyond the deactivation radius.
- **What stays:** anything named by I/O, a parent, a patrol, a visgroup or a cutscene; doors, movers, triggers, water, gravity volumes, screens and groups; props, portals, path nodes, speakers and logic; lights with a cookie, path or parent, or under a sky cycle; monsters that are still alert.
- **The file** is made when Play starts, unsaved edits included, and is gone when it ends.
- **Limits:** the editor holds the whole map, so opening a map and pressing Play need as much memory as before. Models, textures and sounds stay in memory.
- **To turn it off** for a map, tick **Keep Whole World In Memory In Play** on its Big World entity.

## Terrain

`terrain_stream` streams every terrain's chunks around the camera inside its authored bounds; nothing is re-bounded. `terrain_fill` expands the map's terrain to cover every cell of the world and streams it; with `terrain_infinite` it keeps generating ground around the player instead of stopping at the world's content bounds. `terrain_stream_radius` 0 derives the radius from the activation radius. A map can have several terrains, and every one of them streams. With `terrain_fill`, the first terrain is the one filled over the world and each of the others cuts a hole of its own rectangle in it, welded to the fill along its edge. When Play stops, every terrain returns to its authored bounds and streaming settings.

## In the editor

The editor holds the whole map in memory. What its 3D view draws is up to **View > Camera > Editor > Streaming**:

- **On (Default)**: what is near the camera, as Play does near the player.
- **Off (Whole world)**: the whole map, however far.

It goes back to On whenever a Big World map is opened. The **Cull Dist** box on the bottom bar also limits how far you see.

Things that appear, move or go during Play are filed into cells like the rest of the map.

## Different from 3.6

With split screen, what is live is fitted to each player's own overhead screen.
