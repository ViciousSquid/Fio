> Applies to Fio 3.6.0.0.

# Terrain

A map can carry up to 64 procedural heightfield terrains. Each one's shape is a pure function of world position (a seeded Perlin-noise biome, plus an optional heightmap image, sculpt offsets and box cut-outs), so nothing but the parameters is stored in the map file. Terrains that touch are **welded** into one surface: no step, crease or crack where they meet, and their biomes blend into each other across the join. At run time each terrain is cut into square chunks; each resident chunk holds one height grid that the renderer draws on the GPU and that collision interpolates, so the player stands on exactly the surface that is on screen.

| Concern | Owner |
|---|---|
| Height function, sculpt, heightmap, CSG cuts, paint, grass, LOD, welding, resizing, save/load | `engine/terrain.py`: `Terrain`, `BiomeConfig`, `BIOMES`, `PerlinNoise`, `TerrainFeatures` |
| A map's several terrains: the level keys, welding, heights across all of them | `engine/terrain_set.py`: `TerrainSet`, `weld_terrains`, `MAX_TERRAINS` |
| Per-chunk dense state (residency, LOD, the height grid) | `engine/terrain_table.py`: `TerrainTable` |
| Look options, presets, palettes, terracing maths, block mesh | `engine/terrain_style.py`: `TerrainAppearance` |
| Paint files (`<map>.paint`) and stamp import/export | `engine/terrain_stamp.py` |
| Editor panel | `editor/terrain_editor.py`: `TerrainEditorPanel` |
| Brush bar across the top of the 3D view | `editor/terrain_brush_bar.py`, settings in `engine/terrain_brush.py` |
| Sculpt/Stamp menu entry, Clear Sculpt, Clear Texture Paint, Import/Export Stamp | `editor/terrain_brush_actions.py` |
| 3D brush (raycast, sculpt, stamp select/drag) | `engine/view_terrain_edit.py` (delegated from `engine/qt_game_view.py`) |
| 2D resize handles, Shift+click selection in the Top view | `editor/view_2d.py` |
| Lifetime in the editor, adding/removing terrains, Convert To > Terrain, undo, CSG subtract, Big World preview | `editor/main_window.py` |
| Render passes | `engine/renderer/forward/passes.py` and `engine/renderer/hd_high/passes.py`: `render_terrain` |
| Shaders | `engine/shaders.py`: `terrain.vert`, `terrain_mesh.vert`, `terrain.frag`, `grass.vert`, `grass.frag` |

## Terrains in a map

A map has no terrain, one, or several, up to `MAX_TERRAINS` = 64. Together they may cover at most `MAX_TOTAL_CHUNKS` = 65,536 chunks (each one is also held to `Terrain.MAX_BOUNDED_CHUNKS` = 128 × 128 on its own); a terrain past the budget is left out on load with a console message.

- **One is edited at a time.** `MainWindow.terrains` is the list of live `Terrain` objects; `MainWindow.terrain` is the one being edited (the *active* terrain). The Terrain Editor, the brush bar, sculpting and paint all work on the active terrain. Selecting a terrain anywhere makes it the active one.
- **Each has an id**, a 32-character hex string kept in its record. Two records with the same id (a copied record) get a new id on load. A terrain may also have a `name`; without one the editor calls it "Terrain N (Biome)" (`terrain_set.display_name`).
- **Terrains may not overlap.** The editor refuses an addition, a resize or a move that would make two overlap ("Terrains may not overlap"). Where a hand-edited map has overlapping terrains, the first in the list wins.
- **Touching terrains weld** (`terrain_set.weld_terrains`). Two terrains touch when an edge of one lies on an edge of the other along part of its length; a group of terrains that touch, directly or through one another, is welded. Near a join a point's height is the weighted mean of every member's own surface there, so both sides read the same surface. Height, colours, texture layers and grass cross-fade across the join along a meandering line seeded by the terrains' ids, the same every time. A terrain that is disabled, or drawn as `blocks`, is welded to none.
- **Blend width.** How wide the cross-fade is, in chunks: the whole transition, half on each side of the join. Set it on the Biome tab's **Weld / Border > Blend Width** (0.25 to 8, default 2). Where two members disagree, the widest in the group is used on both sides.
- **Snap to neighbour.** A terrain added, converted or resized to within an eighth of a chunk of a neighbour's edge is moved onto it, so the two weld.
- **Collision asks all of them.** `terrain_set.collision_terrain` hands the logic thread `None`, the single terrain, or an immutable `TerrainSet` that answers `get_height_at_safe` and `is_solid` by asking the terrain whose bounds hold the point.

In the map file the first terrain is `terrain_data`, as it always was, and the others are the list `additional_terrains`, written only when there are others (see [Storage in the map](#storage-in-the-map)).

## Using it

| Action | How |
|---|---|
| **Make the first terrain, or open the editor** | **Tools > Terrain Generator…**, or the **Procedural Tools** toolbar button > **Terrain Generator…** (`MainWindow.open_terrain_editor`). With no terrain a `Terrain(seed=42)` is created. The editor opens as an overlay in the Properties dock; the button at its top left pops it out into a window of its own and back |
| **Make a terrain from a brush** | Right-click a brush in a 2D view > **Convert To > Terrain**. The new terrain covers the brush's XZ footprint in whole chunks, centred on the brush, with its lowest point on the brush's floor; the brush is removed. One undo step. Not offered for a locked brush |
| **Add a terrain beside another** | Scene Hierarchy, right-click a terrain > **Add Terrain Beside** > **West (-X)**, **East (+X)**, **North (-Z)** or **South (+Z)**. The new terrain has the same size and look (not its sculpt, paint, cuts, heightmap or name) and is welded to the first. One undo step |
| **Select a terrain** | Click its row in the Scene Hierarchy; **Shift+click** it in the 3D view (when it is what the ray meets first); or **Shift+click** its ground in the Top view where nothing else is under the cursor |
| **Resize it** | Select it: the 2D views show its outline (dashed, orange) and eight handles. See [Resizing](#resizing) |
| **Sculpt or stamp it** | Scene Hierarchy, right-click a terrain > **Sculpt/Stamp**. See [Sculpting and stamping](#sculpting-and-stamping) |
| **Edit its settings** | Double-click its row, or right-click > **Edit Terrain...**. The **Terrain Object:** strip at the top of the editor switches between the map's terrains |
| **Lock it** | Right-click > **Lock** / **Unlock**. A locked terrain is not picked in the 3D view, shows no resize handles, cannot be sculpted, and its editor does not open, as with a locked brush. Saved as `lock` |
| **Name it** | Right-click > **Rename...** (up to 128 characters; empty for none) |
| **Delete it** | Right-click > **Delete Terrain**. The others stay. One undo step |
| **Hide it in the editor** | The `terrain` class in the View filters (see [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)). Terrains are always drawn in Play |
| **Cut a hole** | Select a plain axis-aligned box brush and run CSG Subtract with no target brush; the box is subtracted from the active terrain (see [CSG subtraction](#csg-subtraction)) |

The Scene Hierarchy has a **Terrain** section with one row per terrain. In the 2D views the Top view draws each terrain's bounds as a brown rectangle with its chunk grid and the label `TERRAIN` (`TERRAIN (∞)` when the bounds span more than 100000 chunks); Front/Side views draw a height profile through the centre of each terrain. A solid terrain is outlined with a solid line, a non-solid one with a dashed line (`editor/view_2d.py: View2D.draw_terrain`).

### Resizing

The selected terrain shows a brush's eight handles in each 2D view (`View2D.draw_terrain_handles`). Not while it is locked, or while Big World's "fill world with terrain" owns its bounds.

| Handle | Effect | Method |
|---|---|---|
| An edge across the ground (X, Z) | Moves by whole chunks, to the nearest chunk line, never below one chunk a side. Existing ground stays where it is in the world; ground grown on continues the edge it grew from, flat (its sculpt included); ground shrunk away is cropped, so growing it back gives flat ground again. An edge stops at a neighbour's, and lands on one within an eighth of a chunk | `Terrain.resize_chunks(left, right, front, back)` |
| Top edge in the Front/Side views | Scales the heights about the terrain's lowest point (snapped to the grid when snapping is on) | `Terrain.scale_heights(factor, floor)` |
| Bottom edge in the Front/Side views | Moves the whole surface up or down | `Terrain.raise_heights(dy)` |

While a handle is dragged the view shows the size in units and chunks, and the height. A whole drag is one undo step. Once resized, a terrain saves `height_rect` (the world rectangle its own surface covers), `height_gain` and `height_bias` (the surface is `height_bias + height * height_gain`); a terrain never resized writes none of them.


## Data model

### Coordinates and chunking

- Chunk `(cx, cz)` covers world X `[cx * chunk_size + offset_x, (cx + 1) * chunk_size + offset_x]` and the same in Z.
- The terrain exists for chunk indices `min_chunk_x..max_chunk_x` × `min_chunk_z..max_chunk_z` (inclusive). `Terrain.get_terrain_bounds()` returns the world rectangle `((min_x, max_x), (min_z, max_z))`.
- `chunk_size` is `Terrain.DEFAULT_CHUNK_SIZE` (256.0) × `mesh_scale`. `Terrain.set_mesh_scale(factor)` (minimum 0.01) sets both, frees every chunk and rebuilds. Scaling is uniform: the generator is sampled in terrain space (`(world - offset) / mesh_scale`) and the resulting height is multiplied by `mesh_scale`, so relief keeps its proportions.

### Height function

`Terrain._get_raw_heights_batch` (vectorised) and `_get_raw_height_scalar` (one point) compute, in this order:

1. `x, z = (world - offset) / mesh_scale`.
2. `h = rolling_hills(x, z, hills_scale) * hills_intensity`
   `+ mountains(x, z, mountains_scale, mountains_sharpness) * mountains_intensity` (if `mountains_enabled`)
   `+ valleys(x, z, valleys_scale, valleys_depth)` (if `valleys_enabled`; the value is negative)
   `+ plateaus(x, z, plateaus_scale, plateaus_flatness) * plateaus_intensity` (if `plateaus_enabled`).
   The feature functions are `TerrainFeatures.get_*_batch`; they use three `PerlinNoise` generators seeded `seed`, `seed + 1000` and `seed + 2000`.
3. `h = clamp((h + 1) / 2, 0, 1)`; `base = base_height + h * height_scale + offset_y`.
4. `base += heightmap sample` (see [Heightmap overlay](#heightmap-overlay)).
5. `base += sculpt offset` (bilinear over the sculpt grid).
6. `base *= mesh_scale`.
7. CSG cuts are applied in world units.

`_get_heights_batch` / `_get_height_scalar` then apply terracing from the appearance (`terrace_mode`); that is the surface that is built, drawn and collided with.

### Biomes

`BiomeConfig` is a dataclass; `BIOMES` holds the 13 built-in presets. A new terrain starts as `DEFAULT_BIOME = 'rocky_mountains'`.

| Field | Default | Meaning |
|---|---|---|
| `name` | — | Display name |
| `base_height` | 0.0 | Height of the lowest ground, terrain-space units |
| `height_scale` | 200.0 | Height range above `base_height` |
| `hills_scale`, `hills_intensity` | 0.005, 1.0 | Rolling-hills frequency and weight |
| `mountains_enabled`, `mountains_scale`, `mountains_intensity`, `mountains_sharpness` | False, 0.002, 1.0, 1.0 | Ridge-noise mountains |
| `valleys_enabled`, `valleys_scale`, `valleys_depth` | False, 0.003, 0.5 | Valleys (subtractive) |
| `plateaus_enabled`, `plateaus_scale`, `plateaus_intensity`, `plateaus_flatness` | False, 0.004, 0.5, 0.7 | Plateaus / mesas |
| `color_gradient` | 4 stops | `[(height 0..1, (r, g, b)), …]`; the untextured ground colour. The heightfield shader uses at most `Terrain.MAX_GRADIENT_STOPS` = 32 stops |
| `trees_enabled`, `tree_density`, `blend_weights`, `terrain_height_scale` | False, 0.0, (1.0, 0.3, 0.0, 0.0), 0.003 | Saved with the biome. `trees_enabled`/`tree_density` are read only by `Terrain.generate_tree_data()`, which nothing in the editor or runtime calls; `blend_weights` and `terrain_height_scale` are not read anywhere |

Built-in presets (the last column is the default sand→grass, grass→rock, rock→snow texture boundaries from `terrain_style.BIOME_LAYER_HEIGHTS`):

| Key | Name | `base_height` | `height_scale` | Hills (scale / intensity) | Mountains (scale / intensity / sharpness) | Valleys (scale / depth) | Plateaus (scale / intensity / flatness) | Layer heights |
|---|---|---|---|---|---|---|---|---|
| `grassy_hills` | Grassy Hills | 0 | 200 | 0.005 / 1.2 | off | off | off | 0.06, 0.7, 1 |
| `low_poly_valley` | Low Poly Valley | 10 | 250 | 0.004 / 0.8 | 0.006 / 1.2 / 0.2 | 0.003 / 0.2 | off | 0.05, 0.62, 0.92 |
| `dark_cliffs` | Dark Cliffs | 0 | 350 | 0.008 / 0.5 | 0.005 / 1.8 / 0.9 | off | 0.01 / 0.5 / 0.7 | 0, 0.25, 0.9 |
| `desert_canyon` | Desert Canyon | 20 | 200 | 0.002 / 0.3 | off | 0.004 / 0.4 | 0.005 / 1.5 / 0.95 | 0.72, 0.72, 1 |
| `jagged_peaks` | Jagged Peaks | 50 | 500 | 0.005 / 0.2 | 0.004 / 1.5 / 1 | 0.002 / 0.3 | off | 0.02, 0.22, 0.72 |
| `desert` | Desert | 0 | 100 | 0.008 / 0.8 | off | off | off | 0.8, 0.8, 1 |
| `mountains` | Mountains | 0 | 500 | 0.005 / 1 | 0.002 / 1.5 / 1 | off | off | 0, 0.1, 0.65 |
| `gentle_meadow` | Gentle Meadow | 0 | 80 | 0.003 / 0.8 | off | 0.002 / 0.15 | off | 0.04, 0.85, 1 |
| `rolling_highlands` | Rolling Highlands | 20 | 150 | 0.004 / 0.7 | 0.006 / 0.5 / 0.3 | 0.003 / 0.25 | off | 0.05, 0.6, 0.92 |
| `rocky_mountains` | Rocky Mountains | 50 | 300 | 0.003 / 0.4 | 0.008 / 1 / 0.6 | 0.004 / 0.35 | off | 0, 0.22, 0.75 |
| `desert_mesas` | Desert Mesas | 10 | 180 | 0.004 / 0.5 | off | 0.003 / 0.2 | 0.005 / 0.9 / 0.85 | 0.6, 0.6, 1 |
| `alpine_forest` | Alpine Forest | 30 | 220 | 0.004 / 0.6 | 0.007 / 0.8 / 0.45 | 0.003 / 0.3 | off | 0, 0.45, 0.8 |
| `coastal_cliffs` | Coastal Cliffs | 0 | 120 | 0.005 / 0.5 | 0.01 / 0.6 / 0.7 | off | 0.008 / 0.4 / 0.6 | 0.1, 0.4, 1 |

`Terrain.set_biome(key)` assigns `BIOMES[key]` itself (not a copy), resets `appearance.layer_heights` to the biome default and marks every chunk dirty. The editor's Height and Features controls write straight into `terrain.biome`, so after `set_biome` they edit the shared preset object for the rest of the session. A terrain loaded from a map uses the private `BiomeConfig` built from its `custom_biome`.

### Sculpt offsets

`Terrain.sculpt_offsets` is a sparse dict `{(gx, gz): offset}` on a grid of `sculpt_grid_resolution` (4.0) world units; grid point `(gx, gz)` is at world `(gx * 4, gz * 4)` (not relative to the terrain offset). Sampling is bilinear with missing points reading 0. For batch sampling the dict is packed once into a dense float32 array over its bounding box (`_dense_sculpt`; up to `MAX_DENSE_SCULPT_CELLS` = 16 M cells, beyond which it falls back to per-point lookups).

| Method | Effect |
|---|---|
| `apply_sculpt_at(x, z, radius, strength)` | Adds `strength * (1 - d/radius)²` to every grid point within `radius`; negative `strength` lowers |
| `smooth_sculpt_at(x, z, radius, strength)` | Moves each point toward the mean of itself and its four neighbours by `strength * (1 - d/radius)` |
| `flatten_sculpt_at(x, z, radius, strength)` | Multiplies each stored offset by `1 - strength * (1 - d/radius)`; offsets below 0.01 in magnitude are deleted |
| `clear_sculpt()` | Removes every offset |

Each call marks the chunks overlapping the brush dirty (`TerrainTable.mark_dirty_region`); the built heights stay in place until the rebuild, so collision keeps matching the surface on screen.

### Heightmap overlay

`Terrain.load_heightmap(path)` loads an image as greyscale (Pillow, falling back to `QImage` when Pillow is missing), normalised to 0..1 float32, into `heightmap_data`. The image is stretched over `get_terrain_bounds()` (columns along X, rows along Z) and sampled bilinearly; points outside the bounds get no contribution.

| `heightmap_blend` | Contribution added in step 4 |
|---|---|
| `'additive'` (default) | `(pixel - 0.5) * heightmap_strength` |
| `'replace'` | `base_height + pixel * heightmap_strength + offset_y - procedural`, i.e. the image replaces the procedural height |

`heightmap_strength` defaults to 100.0. The pixel array itself is saved in the map (`heightmap_blob`), not the image path.

### CSG subtraction

`Terrain.csg_subtractions` is a list of world-space boxes `[min_x, min_y, min_z, max_x, max_y, max_z]`. Because the terrain is a heightfield, a cut can only lower the surface: a sample inside the box's XZ footprint whose current height is strictly between `min_y` and `max_y` is lowered to `min_y`.

`Terrain.subtract_aabb(min_corner, max_corner)` adds a cut and returns `False` (adding nothing) when the box has no volume, does not overlap the terrain bounds in XZ, or is already present. The editor calls it from the CSG Subtract operation when there is no target brush and the selected brush is a plain axis-aligned box (`brush_geometry.is_plain_aabb_brush`); a brush with custom convex geometry shows the toast "Terrain CSG requires a plain axis-aligned box brush" and is not applied to the terrain. There is no API or UI to remove a single cut other than undo.

### Texture paint and stamps

Paint is baked into the terrain: each painted chunk owns one RGBA8 map of `TERRAIN_PAINT_RESOLUTION`² = 256×256 texels (`texture_paint_maps[(cx, cz)]`), blended over the ground colour by its alpha in `terrain.frag`.

- A **stamp** is a record `{id, texture, x, z, radius, angle, feather, opacity}` (`Terrain.make_paint_stamp`; `feather` and `opacity` are clamped to 0..1, `id` defaults to a new `uuid4().hex`, the texture path uses forward slashes). The stamp is an ellipse-in-square footprint of the source image, centred at `(x, z)`, rotated by `angle` radians, with a smoothstep edge over `radius * feather` world units.
- `paint_stamps` keeps the records so the editor can select and move them; their baked result is in `texture_paint_maps`, which is what renders and what the game loads.
- `texture_paint_base` is the paint no stamp record owns (free paint, or all the paint of a map saved before stamp records existed). A chunk's paint is the base composited with every stamp over it, in placement order (`_compose_paint_chunk`).

| Method | Effect |
|---|---|
| `add_paint_stamp(x, z, radius, texture, feather=0.25, opacity=1.0, angle=0.0)` | Places and bakes a stamp on top; returns the record, or `None` when the record is invalid or the image cannot be loaded |
| `paint_texture_at(...)` (alias `stamp_texture_at`) | Bakes free paint into the base layer without a record |
| `paint_stamp_at(x, z)` | Id of the topmost stamp whose circle covers the point, or `None` |
| `set_selected_stamps(ids)` | Selected stamps are drawn tinted (`STAMP_SELECT_TINT`: orange, 45 %) from an editor-only display copy |
| `move_paint_stamps(ids, dx, dz, defer=False)` | Moves stamps and rebakes the chunks they leave and enter; `defer=True` updates only the display copy until `finish_stamp_edit()` |
| `merge_paint_stamps(records)` | Add or update by id; idempotent; returns the number changed |
| `clear_texture_paint()` (alias `clear_texture_stamps`) | Removes all paint and all stamp records |

Source images are loaded through `QImage` (`_load_texture_rgba`), so baking paint needs PyQt5; up to 64 images are cached per terrain.

**Paint files** (`engine/terrain_stamp.py`). A saved map keeps its terrain paint beside it in `<map name>.paint` (minified JSON), not in the map's own JSON: the baked paint, the paint no stamp owns, and the placed stamps. It is a delta over the map: whoever loads the map (the editor, the engine reading a `.fiopak`, the Android player) lays the paint file over the map's terrains. A map without its paint file is the same map with unpainted ground.

```json
{
  "format": "terrain_paint",
  "version": 1,
  "stamps": [
    {"id": "3f2c…", "texture": "assets/textures/moss.png",
     "x": 128.0, "z": -64.0, "radius": 32.0,
     "angle": 0.0, "feather": 0.25, "opacity": 1.0}
  ],
  "paint": {"texture_paint_resolution": 256, "texture_paint": [...], "texture_paint_base": [...]},
  "terrains": {"<terrain id>": {"stamps": [...], "paint": {...}}}
}
```

- `stamps` and `paint` belong to the first terrain; `terrains` holds the paint of the others, by terrain id, and is written only when one of them is painted.
- Saving writes the paint file first, then the map. A map whose terrain has paint gets `"paint_file": true` in its `terrain_data`; loading such a map without the file beside it warns "`<name>.paint` was not found so this map will not display paint/stamps". With no paint, no file is made, and one already there is emptied so it cannot bring cleared paint back.
- A map saved before paint moved out still carries its paint in the JSON and keeps it. A `.terrainstamps` file from an earlier build is read when no `.paint` is beside the map.
- **Import Stamp…** lays a file's *stamps* onto the active terrain, so they can be put back on a map whose heights have changed. Importing is idempotent: stamps are matched by id, a stamp already there is left alone (or moved back to the file's position), and applying the same file twice never duplicates one. It accepts `.paint`, `.terrainstamps` and `.stamp` files (format `terrain_paint`, or `terrain_stamp` for a stamps-only file from an earlier build). `load_stamp_file(path)` raises `StampError` for unreadable JSON, a wrong `format`, a `version` outside 1..`STAMP_VERSION`, or a non-list `stamps`. Import is one undo step and reports "Stamp already applied — nothing changed" when nothing was merged.
- **Export Stamp…** writes the active terrain's paint and stamps to a `.paint` file (default `<map path without extension>.paint`, or `untitled.paint` for an unsaved map). It needs at least one placed stamp.


### Appearance

`Terrain.appearance` is a `terrain_style.TerrainAppearance`. `sanitize()` clamps every field on load and after every change, so bad map data cannot break a draw.

| Field | Default | Range / values | Meaning |
|---|---|---|---|
| `preset` | `'natural'` | preset key or `'custom'` | Name of the preset the options came from |
| `terrace_mode` | `'none'` | `none`, `smooth`, `sharp`, `blocks` | Shape of the surface; changes collision too |
| `terrace_step` | 12.0 | 1..200 | Terrain-space height of one step / block level |
| `terrace_ramp` | 0.35 | 0.05..1 | Share of each step spent on the riser (`smooth`, `sharp`) |
| `block_size` | 16.0 | 2..128 | Terrain-space footprint of a column (`blocks`) |
| `skirt` | True | bool | `blocks`: solid side walls at the terrain edge |
| `strata` | True | bool | Smooth terrain: cliff walls of rock strata at the terrain's edge (the edge of the world). Not drawn in `blocks` mode |
| `strata_layers` | 24 | 4..80 | Rock beds a strata wall shows from its foot to the top of the terrain |
| `color_mode` | `'natural'` | `natural`, `palette`, `bands` | Biome gradient / textures, palette graded by height, or strata bands |
| `palette` | `'meadow'` | `forest_tiles`, `meadow`, `dusty_tiles`, `highland_strata`, `island_strata`, `canyon_strata`, `alpine`, `autumn`, `mono`, `custom` | Palette for `palette` / `bands` |
| `custom_palette` | None | 2..8 RGB colours | Colours of the `custom` palette |
| `band_height` | 12.0 | 1..200 | Terrain-space height of a colour band and contour interval |
| `layer_heights` | None | three sorted 0..1 values | Sand→grass, grass→rock, rock→snow boundaries as fractions of the terrain's height range; `None` uses the biome default |
| `layer_blend` | 0.05 | 0.005..0.3 | Half-width of each layer transition |
| `slope_rock` | 0.8 | 0..1 | How strongly steep ground turns to rock |
| `contour_lines`, `contour_width` | 0.0, 1.5 | 0..1, 0.5..6 px | Contour line darkness and width |
| `grid_lines`, `grid_size` | 0.0, 16.0 | 0..1, 1..256 | Tile grid darkness and terrain-space tile size |
| `cell_variation` | 0.0 | 0..1 | Per-tile brightness jitter |
| `wall_color`, `wall_amount`, `wall_stripes` | (0.78, 0.45, 0.16), 0.0, 0.0 | colour, 0..1, 0..1 | Cliff tint and stripes |
| `speckle_color`, `speckle_amount` | (0.12, 0.30, 0.10), 0.0 | colour, 0..1 | Shrub dots |
| `patch_color`, `patch_amount` | (0.50, 0.55, 0.30), 0.0 | colour, 0..1 | Ground patches |
| `smooth_shading` | False | bool | Light with the smooth normal instead of the flat face normal |
| `light_steps` | 0 | 0..8 | Quantised lighting bands; 0 = continuous |
| `dither_levels` | 0 | 0..32 | Dithered colour levels per channel; 0 = off |
| `fixed_lighting` | False | bool | The **Sky** checkbox. On: the terrain's own fixed sun, fill and sky light. Off: lit by the map's ambient and lights, exactly as a brush is |

Lengths given in terrain space (`terrace_step`, `block_size`, `band_height`, `grid_size`) are multiplied by `mesh_scale` before use.

- `Terrain.set_appearance(**options)` changes options by name (unknown names raise `AttributeError`). Changing anything other than `layer_heights`, `layer_blend` or `slope_rock` without also passing `preset` sets `preset = 'custom'`. If `shape_key()` changed, every chunk is rebuilt; otherwise the change is uniforms only.
- `Terrain.apply_appearance_preset(name)` resets every option to the preset, keeping the three texture-layer options. Presets (`terrain_style.PRESETS`): `natural`, `voxel_blocks`, `retro_tiles`, `painted_strata`, `island_terraces`, `canyon_strata`.
- `Terrain.set_palette_color(index, rgb)` and `resize_palette(count)` (2..8) turn the current palette into a custom copy.

**Terracing** (`terrain_style.terrace_heights`): for `smooth` and `sharp`, each step of height `step` is flat for `1 - ramp` of its span and climbs to the next level over the remaining `ramp` (smoothstep for `smooth`, linear for `sharp`); the result is continuous. `blocks` samples the height at the centre of the `block_size` cell containing the point and floors it to whole steps.

**Texture layers**: with **Tex** (`use_textures`) on and `color_mode == 'natural'`, `terrain.frag` blends `sand.jpg`, `grass.jpg`, `rock.jpg` and `snow.jpg` from `assets/textures/terrain/` by normalised height (a partition of unity built from three smoothsteps, mirrored in `terrain_style.layer_weights`), with rock on steep ground. A boundary at ≤ 0.001 or ≥ 0.999 is pushed off the range so that layer never appears. The height range used for normalisation is estimated once from a 48×48 sample grid over the authored bounds (`Terrain._layer_height_range`) and cached until the whole terrain's shape changes; sculpting does not move the layers. Textures repeat every `Terrain.TILING_SCALE` = 64 world units. Without textures the ground uses the biome `color_gradient`, normalised per chunk by that chunk's own height range.

`flat_mode` draws the terrain in uniform grey (0.7) and forces textures off; heights and collision are unchanged.

### Grass

Grass is a separate instanced pass. For each chunk the CPU scatters tufts deterministically (seeded from the terrain seed and the chunk coordinate), keeps those on ground flatter than `GRASS_MIN_NORMAL_Y` = 0.78, inside the grass height range and outside broad noise clearings, and uploads one 9-float record per blade (`x, y, z, size, yaw, tint, ground r, g, b`); the vertex shader builds and animates the blade.

| Setting | Default | Notes |
|---|---|---|
| `grass_enabled` | True on a new terrain (`DEFAULT_GRASS_ENABLED`) | |
| `grass_density` | 0.02 tufts per square world unit | Clamped to 0..`MAX_GRASS_DENSITY` (0.24) |
| `grass_height` | 5.0 world units (`DEFAULT_GRASS_HEIGHT`) | Clamped to `GRASS_HEIGHT_LIMITS` = 0.1..256; a shader uniform, no rebuild |
| `grass_color` / `grass_color_custom` | Ground-matched | With `grass_color_custom` False each blade takes the colour of the ground under it |
| `grass_tip_color` | None | None derives a sun-bleached shade of the blade colour |
| `grass_height_range` | None | `(lowest, highest)` as fractions of the height range; None follows the grass texture layer (`layer_heights[0]..layer_heights[1]`) |

Fixed parameters (instance attributes of `Terrain`): 5 blades per tuft within a 2.5-unit radius, at most 4096 tufts per chunk (the cap scales up proportionally for densities above `LEGACY_GRASS_DENSITY_MAX` = 0.06), blade half-width 0.35, detailed blades (5 segments) nearer than 700 units morphing to a single triangle from 350, fade-out from 2400 and no grass beyond 3072 units, wind strength 0.65. `Terrain.set_grass(enabled, density=None, color=None, tip_color=None, height_range=None, height=None)` is the one entry point; `color='ground'`, `tip_color='auto'` and `height_range='auto'` return to the defaults.

## Storage in the map

The first terrain is the top-level `terrain_data` object of the map file and the others are the list `additional_terrains` (see [Map format](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json))); each record is written by `Terrain.to_dict()` and read by `Terrain.from_dict()`. A build from before several terrains loads only the first. The paint is not in the record: it is in the map's paint file (see [Texture paint and stamps](#texture-paint-and-stamps)). The "default on load" column is what a record that omits the key gets, which is deliberately not always the default of a newly created terrain.

| Key | Type | Default on load | Meaning |
|---|---|---|---|
| `id` | string | a new id | The terrain's id (up to 64 characters); always written |
| `name` | string | `""` | Written only when the terrain has a name |
| `lock` | bool | false | Written only when locked |
| `blend_width` | float | 2.0 | Chunks; written only when not the default. Clamped to 0.25..8 |
| `height_rect` | `[x0, x1, z0, z1]` | none | Written once the terrain has been resized: the world rectangle its own surface covers |
| `height_gain`, `height_bias` | float | 1.0, 0.0 | Written only when not the default (the 2D views' top and bottom handles) |
| `enabled` | bool | true | Drawn and collidable at all |
| `solid` | bool | true | Player collides with it |
| `seed` | int | 42 | Noise seed |
| `biome` | string | — | Display name of the biome (informational; shown in the scene hierarchy). Only used as a preset key if it matches a key of `BIOMES` and no `custom_biome` is present |
| `custom_biome` | object | — | Full `BiomeConfig.to_dict()`; always written, and replaces the biome on load |
| `chunk_size` | float | 256.0 | World size of a chunk |
| `mesh_scale` | float | `chunk_size / 256` | Uniform scale |
| `base_resolution` | int | 48 | Saved and loaded, but not read by the mesher (see [Editor panel](#editor-panel)) |
| `offset_x`, `offset_y`, `offset_z` | float | 0.0 | World offset |
| `min_chunk_x`, `max_chunk_x`, `min_chunk_z`, `max_chunk_z` | int | -2, 2, -2, 2 | Inclusive chunk bounds |
| `use_textures` | bool | false | Height-layered textures (a new terrain starts with true) |
| `flat_mode` | bool | false | Grey untextured look |
| `grass_enabled` | bool | false | (a new terrain starts with true) |
| `grass_density` | float | 0.02 | |
| `grass_height` | float | 5.0 | |
| `grass_color` | `[r, g, b]` | biome's first gradient colour | |
| `grass_color_custom` | bool | true if `grass_color` is present | |
| `grass_tip_color` | `[r, g, b]` or null | null | |
| `grass_height_range` | `[lo, hi]` or null | null | |
| `appearance` | object | all defaults | `TerrainAppearance.to_dict()` |
| `sculpt_tiles` | `[{"tile": [tx, tz], "data": "<base64>"}, …]` | none | Sculpt offsets as compressed tiles of 32 × 32 grid cells, written only when there are any: `data` is base64 of zlib of the tile's cell indices (`uint16`) then their `float64` offsets byte plane by byte plane. Exact: a round trip gives the same heights |
| `sculpt_offsets` | `[[gx, gz, offset], …]` | none | Read from maps saved before `sculpt_tiles`; never written |
| `sculpt_grid_resolution` | float | 4.0 | Written with `sculpt_tiles` |
| `csg_subtractions` | `[[min_x, min_y, min_z, max_x, max_y, max_z], …]` | none | Entries that are not six numbers or have no volume are dropped on load |
| `paint_file` | bool | — | `true` when the map has a paint file beside it holding this terrain's paint (set on the first terrain) |
| `texture_paint_resolution`, `texture_paint`, `paint_stamps`, `texture_paint_base` | | none | The paint. Saved in the paint file, not the map; still read from the record of a map saved before paint moved out. `texture_paint` is `[{"coord": [cx, cz], "data": "<base64 of zlib of resolution·resolution·4 RGBA bytes>"}, …]`; paint saved at another resolution is converted on load |
| `texture_stamps` | legacy list of `{texture, bounds: [min_x, min_z, max_x, max_z], angle, feather, opacity}` | — | Read-only migration: baked into the paint once on load, never written |
| `heightmap_blob` | string | none | base64 of a `.npy` file holding the 2-D heightmap array. Loaded with `allow_pickle=False`; an unreadable, non-numeric or non-2-D blob drops the heightmap, not the map |
| `heightmap_strength`, `heightmap_blend` | float, string | 100.0, `additive` | Written only with a heightmap |

While the editor previews a Big World "fill world with terrain", `to_dict()` writes the *authored* bounds and `enabled` flag, never the widened preview.

**Validation** (`engine/level_validation.py`) checks `terrain_data` and every record of `additional_terrains` before a map loads: the seed, number fields, string, object and list fields, the custom biome's numbers, `sculpt_offsets` triples, `csg_subtractions`, and that `additional_terrains` is a list of at most 63 records with string ids.

**Undo**: changes to the terrains themselves (Convert To > Terrain, Add Terrain Beside, Delete Terrain, Rename, a resize drag) are undo steps: each records the map's terrains as they were (`MainWindow.save_terrain_state`). Ordinary checkpoints carry four fields of the active terrain: `csg_subtractions`, `texture_paint`, `paint_stamps` and `texture_paint_base` (`editor/editor_state.py`), so paint, stamps and cuts undo. Sculpting, biome, heightmap and appearance changes are not undo steps.

## Editor panel

`TerrainEditorPanel` (`editor/terrain_editor.py`) edits the active `Terrain` directly and emits `terrain_changed`; `MainWindow.on_terrain_changed` then copies `terrain.to_dict()` into the map's record and repaints. A 500 ms timer refreshes the stats line (`Visible: N chunks | Culled: N | Triangles: N`).

**Top row**: the pop-out button (the panel as a window of its own, or back in the Properties dock), *Regenerate* (marks every chunk dirty), *Reset Defaults*, *Close*.

*Reset Defaults* restores the default biome, textures on, grass on, bounds −2..2 and `chunk_size` 256. It also sets the seed and offset spin boxes to 42 / 0, but does so with change handling suppressed, so the terrain's `seed`, offsets and `mesh_scale` keep their previous values until one of those controls is next edited.

**Terrain Object strip**: a purple strip under the top row with **Terrain Object:**, a list of the map's terrains (by display name) and the chosen terrain's short id. Choosing one makes it the active terrain; every tab, and the brush bar, is then about that one.

**Option checkboxes**

| Control | Writes |
|---|---|
| **Tex** | `Terrain.set_use_textures` (textured ground) |
| **W/F** | `terrain.wireframe` (not saved) |
| **Flat** | `terrain.flat_mode` |
| **Solid** | `terrain.solid` |
| **Sky** | `appearance.fixed_lighting`. On: the terrain's own sun, fill and sky light, whatever lights the map has. Off (the default): lit as brushes are, by the map's ambient and its lights |

**Biome tab**: *Biome Preset* combo (`set_biome`) with a gradient preview; *Base Height* (−500..500, step 5) and *Height Scale* (10..500, step 10) write `biome.base_height` / `biome.height_scale`; **Weld / Border** > *Blend Width* (0.25..8 chunks, step 0.25; `set_blend_width`); *Random Seed* (0..999999) with *Randomize* (`set_seed`).

**Appearance tab**: one control per `TerrainAppearance` option.

| Group | Controls |
|---|---|
| Look | *Preset* (the six presets plus *Custom*) |
| Shape | *Terracing* (Off, Smooth Terraces, Sharp Terraces, Blocks), *Step Height*, *Riser Share* (%), *Block Size*, *Solid sides at the terrain edge (Blocks)* |
| Strata | *Strata* (cliff walls of rock strata at the terrain's edge), *Strata Layers* |
| Colour | *Colour Source* (Natural (biome / textures), Palette by Height, Strata Bands), *Palette*, up to eight colour swatches with −/+ to change the count, *Band Height* |
| Texture Height Layers | *Sand → Grass*, *Grass → Rock*, *Rock → Snow* (%), *Blend Width*, *Rock on Slopes*, *Biome Defaults* (sets `layer_heights` back to None) |
| Surface Detail | *Contour Lines*, *Line Width (px)*, *Tile Grid*, *Tile Size*, *Tile Variation*, *Cliff Colour / Tint / Stripes*, *Shrub Colour / Dots*, *Patch Colour*, *Ground Patches* |
| Shading | *Smooth shading*, *Light Bands*, *Colour Depth* (Sky is on the options row) |

**Features tab**: *Grass* (Enable Grass; Height; Density slider in steps of 0.0001 shown as a percentage of the 0.02 default; Blade Colour / Match Ground; Tip Colour / Auto; Lowest / Highest growth height; Follow Texture Layers), then *Rolling Hills* (Scale 0.001..0.05, Intensity 0..1.5), *Mountains* (enable, Scale 0.001..0.05, Intensity 0..2, Sharpness 0..1), *Valleys* (enable, Scale 0.001..0.02, Depth 0..1), *Plateaus / Mesas* (enable, Scale 0.001..0.02, Intensity 0..1.5, Flatness 0..1). These write the corresponding `BiomeConfig` fields and mark every chunk dirty.

**Size tab**

- *World Size (Chunks)*: Min/Max X and Z, each −20..20 → `Terrain.set_bounds`. *Size Presets*: Tiny (1×1), Small (3×3), Medium (5×5), Large (7×7), Huge (11×11).
- *Triangle Size → Vertices per Chunk* (4..64) and its presets (Very Chunky 8, Chunky 12, Medium 20, Smooth 32) write `terrain.base_resolution`. The mesher does not read `base_resolution`: chunk resolution comes only from `Terrain.LOD_RESOLUTIONS`, so this control marks chunks dirty and changes the saved value but not the geometry. The spin box is always initialised to 16 when the panel opens.
- While Big World "Fill world with terrain" owns the bounds, the bounds controls and size presets are disabled and a note is shown (`set_bigworld_managed`).

**Scale tab**: *Physical Mesh Scale* buttons 1×, 2×, 4×, 8×, 16× → `set_mesh_scale`. *Tiling Scale* buttons multiply the current chunk bounds by 2, 4 or 8 (limited by the −20..20 spin range); *Reset Grid* applies −2..2.

**Position tab**: *X Offset*, *Z Offset* (−10000..10000, step 50), *Y Offset* (−500..500, step 5).

**Heightmap tab**: *Load Image…* (png, jpg, jpeg, bmp, tif, tiff), *Clear*, *Strength* (1..2000), *Blend Mode* (Additive / Replace).

## Sculpting and stamping

Sculpting and stamping start from a terrain's right-click menu in the Scene Hierarchy: **Sculpt/Stamp** (checked while on). It selects the terrain, makes it the active one and turns on the 3D brush. Choosing the entry again or selecting something else stops it; **Esc** clears a stamp selection, or with none stops it. A locked terrain cannot be sculpted. The brush is never active in Play. While it is active the cursor becomes a cross and an orange circle shows the brush footprint where the mouse ray hits the terrain.

**The brush bar** runs across the top of the 3D view while the brush is active (`editor/terrain_brush_bar.py`). None of its controls take the keyboard focus, so the 3D view's keys keep working while a slider is dragged.

| Control | Range / default | Effect |
|---|---|---|
| Mode word (**Sculpt** / **Stamp**) | | A click switches between sculpting and stamping |
| Sculpt tool (**Raise ▾**) | Raise / Lower / Flatten / Smooth | Its menu, or the mouse wheel over it, picks the tool. Sculpt mode only |
| Stamp thumbnail | | Stamp mode only: the texture a click will stamp (the Asset Browser's selection) |
| **Size** | 8..512, default 64 | World-space *diameter*; the radius passed to the terrain is half of it |
| **Intensity** (Sculpt) | 1..200, default 20 | Raise/Lower: `apply_sculpt_at(±strength)`. Flatten: `flatten_sculpt_at(min(strength / 20, 1))`. Smooth: `smooth_sculpt_at(min(strength / 20, 1))` |
| **Intensity** (Stamp) | 0..100 %, default 100 | Stamp opacity |
| **Feather** (Stamp) | 0..100 %, default 25 | Stamp edge softness |
| **⋯** | | **Clear Sculpt**, **Clear Texture Paint** (one undo step), **Import Stamp…**, **Export Stamp…** for the active terrain |

| Key | Effect |
|---|---|
| `[` / `]` | Shrink / grow the brush by a factor of 1.25 |
| `Shift+[` / `Shift+]` (or `{` / `}`) | Lower / raise the intensity (sculpt strength, or stamp opacity by a tenth) |

Mouse in the 3D view while the brush is active (`engine/view_terrain_edit.py`):

- **Sculpt**: pressing applies the tool at the hit point, and dragging keeps applying it along the stroke. The map's terrain record is brought up to date once, when the stroke ends.
- **Stamp**: left click bakes the texture selected in the Asset Browser as a new stamp (radius = brush radius, the bar's opacity and feather, angle 0). The texture is stored relative to the project root when it lies inside it. With no texture selected a toast asks to select one. Each click is one undo step.
- **Select stamps**: Shift+click a stamp adds it to the selection; Shift+click a selected stamp (without dragging) removes it; Shift+click empty ground clears the selection.
- **Move stamps**: press on a selected stamp and drag; all selected stamps move together and the drag is one undo step. Arrow keys nudge the selection by one grid step of the active 2D view (16 units when its grid is hidden), ×5 with Shift, Up/Down along −Z/+Z, snapping the first selected stamp to the grid when the grid is visible; a run of key repeats within 350 ms is one undo step (`MainWindow._nudge_terrain_stamps`).

`raycast_terrain` marches the mouse ray up to 5000 units (4-unit steps, 8 beyond 200, 16 beyond 500) and refines the first crossing with 12 bisection steps. The brush settings also know a `smooth` tool (`smooth_sculpt_at`, pulled by `strength / 20`), which the bar's tool menu does not offer.


## Runtime

### TerrainTable

`TerrainTable` is the dense, GL-free projection of the terrain: one row (slot) per resident chunk, in parallel NumPy columns. It is a cache — discarding it and streaming again reproduces it exactly.

| Column | dtype | Meaning |
|---|---|---|
| `coord` | int64 ×2 | Chunk index `(cx, cz)` |
| `key` | int64 | `coord` packed (`pack_keys`) for vectorised membership tests |
| `live` | bool | Slot in use |
| `order` | int64 | Allocation counter (tie-break for the build queue) |
| `world` | float64 ×2 | World origin of the chunk, frozen at allocation |
| `size` | float64 | Edge length, frozen at allocation |
| `dirty` | bool | Heights no longer match the height function |
| `built` | bool | A grid has been built |
| `lod` | int8 | Index into `LOD_RESOLUTIONS` the grid was built at |
| `target_res`, `stable` | int32 | LOD hysteresis state |
| `grid_res` | int32 | Quads per side of the built grid |
| `min_y`, `max_y` | float64 | Height span of the drawn grid |
| `version` | int64 | Bumped on every build; the renderer re-uploads a slot whose version it has not seen |
| `seq` | int64 | Sequence lock; odd while the row is being written or is free |
| `grass_dirty` | bool | Grass instances need rebuilding |
| `heights` | float32 51×51 | The height grid. Drawn point `(i, k)` is `heights[i + 1, k + 1]`; the one-sample border ring (`GRID_BORDER` = 1) exists only so normals at chunk edges match the neighbour |

`MAX_GRID` = 49 (LOD 0 has 48 quads per side), `STORED_GRID` = 51. `slot_of_coord` maps `(cx, cz)` to a slot. `generation` is bumped when the columns are reallocated. Rows whose frozen `world`/`size` no longer match the terrain's `chunk_size`/offset are released each frame by `prune_stale_geometry` and re-created.

Threading: the table has one writer (the thread that builds chunks, i.e. the GUI thread in `Terrain.advance`; with `Terrain.BACKGROUND_BUILDS` (on in `main.py`) a `TerrainBuilder` thread computes a height grid from numbers captured when it was requested and the GUI thread still writes the table). `TerrainTable.height_at` is safe from any thread: it reads `seq` and `generation` before and after and returns `None` if either changed, if the row is being written, or if the chunk is not built.

### Residency, LOD and culling

A terrain holds no GL. Each frame the host calls `Terrain.advance(camera_pos, frustum_planes)` -- streaming, pruning, LOD hysteresis and chunk building, before the frame and without GL -- then `Terrain.publish()`, which returns an immutable `TerrainFrame` (`engine/terrain_frame.py`: the dense `TerrainTable`, per-slot grass and block-mesh products, the paint maps, the appearance as numbers). The renderer draws that frame with `engine/renderer/core/terrain_gl.py: TerrainGL`, which owns the programs, height and paint pages, index arrays and grass and block buffers:

1. **Residency.** Without streaming, `TerrainTable.ensure_bounds` makes every chunk inside the bounds resident. With `Terrain.streaming` on, `TerrainTable.stream` keeps every in-bounds chunk whose nearest point is within `stream_radius` (default 4096) of the camera in XZ and evicts chunks beyond `stream_radius + stream_evict_padding` (512).
2. **Culling.** `TerrainTable.visible` tests each chunk's box (measured height span ± 10 for built chunks; unbounded height for unbuilt ones) against the frustum planes the renderer passes in. Those are the same planes the entity passes cull against and their far plane is the view distance. Culling decides only what is drawn; mesh upkeep runs for every resident chunk.
3. **LOD.** `TerrainTable.schedule` picks a target resolution per chunk from the squared XZ distance to the chunk's nearest point:

   | Distance to nearest point | Quads per side |
   |---|---|
   | inside the protected zone (`NEAR_DETAIL_RADIUS` 4096 + one chunk size; capped to `stream_radius` when streaming) | 48 |
   | < 4608 | 48 |
   | 4608 – 6144 | 32 |
   | 6144 – 8192 | 16 |
   | ≥ 8192 | 8 |

   A change of LOD outside the protected zone must hold for `LOD_HYSTERESIS_FRAMES` = 10 consecutive frames; a promotion into the protected zone is immediate.
4. **Build queue.** Dirty or unbuilt chunks first, then visible ones, then nearest. At most `MAX_UPDATES_PER_FRAME` = 2 chunks are built per frame, and the second only if less than `UPDATE_BUDGET_MS` = 4 ms has elapsed; one is always built. Grass has its own queue with the same per-frame cap.

In the editor, a camera-streamed (Big World) map turns streaming on at load with the stream's activation radius. In Play, the Big World plugin drives `set_world_extent` / `set_streaming` and restores the authored values on stop; see [BigWorld Plugin](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin).

### Rendering path

Both renderers draw terrain with the same `render_terrain` pass: `engine/renderer/forward/passes.py` (Forward) and `engine/renderer/hd_high/passes.py` ([HD_High](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer)). Each draws the published frame of the first terrain (`config['terrain']`) when it is enabled, then every other enabled terrain in `config['terrains']`, each with a `TerrainGL` of its own; a terrain no longer drawn has its GL freed. The 3D view passes no terrain when the `terrain` view-filter class is hidden outside Play.

1. The renderer binds its own `terrain` program to the terrain (`setup_terrain_shader`) and loads the four ground textures. The renderer keeps one `TerrainGL` under the frame's key and frees it when the key changes or the renderer is retired.
2. Lights: the terrain shader takes at most `shaders.MAX_LIGHTS_TERRAIN` = 8 lights; when more are in range the 8 nearest the camera are used. Up to `MAX_SHADOW_LIGHTS` = 8 shadow cube maps are bound (a 1×1 placeholder fills unused units). Fog and ambient values are handed over as `env_uniforms`.
3. `TerrainGL.render(frame, ...)` draws every visible built chunk.
   - **Heightfield** (all modes except `blocks`): there is no vertex buffer. Each chunk's height grid is one layer of an `R32F` `GL_TEXTURE_2D_ARRAY` page (up to 512 layers per page, 51×51 texels), and the chunk is drawn indexed (`terrain_indexed.vert` with flat face outputs, one shared index array per resolution); `terrain.vert` rebuilds position, flat normal, colour, UV and smooth normal from the grid. Paint maps live in `RGBA8` array pages of 128×128.
   - **Blocks**: each chunk has a 14-float-per-vertex mesh (`terrain_style.build_block_mesh`: position 3, normal 3, colour 3, uv 2, smooth normal 3) drawn with `terrain_mesh.vert`.
4. Chunk builds for this frame, then the grass pass.

`Terrain.gl_context` is set by the 3D view to a callable that makes its GL context current, because the terrain deletes GL objects from the GUI thread (opening a map, the terrain editor). A `Terrain` can be constructed with no GL context; its programs are compiled at first draw. Wireframe draws the terrain with `GL_LINE` polygon mode.

After drawing, `terrain.visible_chunks`, `culled_chunks`, `total_triangles` and `drawn_slots` describe the frame. The System Monitor adds terrain triangles to its totals, and the Debug Tables tool can show the `TerrainTable` (see [Debug Tables](https://github.com/ViciousSquid/Fio/wiki/Debug-Tables)).

### Collision and physics

| API | Returns |
|---|---|
| `Terrain.is_solid()` | `enabled and solid` |
| `Terrain.get_height_at(x, z)` | Height of the built surface at a world point: the table's height grid interpolated over the same two triangles per quad the renderer draws. Falls back to the height function when the chunk is not resident or not built. In `blocks` mode the point is first moved to its block centre |
| `Terrain.get_height_at_safe(x, z)` | `None` when the terrain is disabled or the point is outside the bounds, else `get_height_at` |

With several terrains the logic thread is given a `TerrainSet` (see [Terrains in a map](#terrains-in-a-map)), which answers the same calls by asking the enabled terrain whose bounds hold the point; `get_heights_at_safe(xs, zs)` answers many points at once, NaN off every terrain.

| Consumer | How it uses the terrain |
|---|---|
| The player (`engine/player.py: Player.update`, called from the logic thread with `logic.world_runtime.terrain`, for both players in split-screen) | After brush collision, if the terrain `is_solid()` and the player's feet are below `get_height_at_safe(pos.x, pos.z)`, the player is placed on the surface, vertical velocity is zeroed, `on_ground` is set and `ground_object` is the terrain. This is a vertical clamp only: there is no sideways collision with steep terrain |
| Physics bodies ([Soma](https://github.com/ViciousSquid/Fio/wiki/Physics)) | Through `SpatialGrid.terrain_heights(x, z)`, the same built surface the player stands on, when the terrain is solid (see [Spatial Grid](https://github.com/ViciousSquid/Fio/wiki/Spatial-Grid)) |
| The Deathmatch plugin | Samples `get_height_at_safe` for bot navigation (`plugins/deathmatch/navigation.py`) |

Monsters, hitscan and projectiles do not test against the terrain.

The editor gives the running world its terrains (`MainWindow._publish_terrains`: weld them, then set `logic_thread.world_runtime.terrain`) whenever it creates, loads, adds or removes one.

## Extending

- A new biome is a new `BiomeConfig` entry in `BIOMES` plus a row in `terrain_style.BIOME_LAYER_HEIGHTS`; the editor combo is filled from `BIOMES`.
- A new look preset is an entry in `terrain_style.PRESETS` and `PRESET_LABELS`; a new palette is an entry in `PALETTES` and `PALETTE_LABELS`.
- A new appearance option needs a `TerrainAppearance` field (clamped in `sanitize`), and if the shader reads it, a name in `terrain_style.UNIFORM_NAMES` and a value in `shader_uniforms`. Options that change geometry must be part of `shape_key()`.
- Any change to the height function must go through both the scalar and the batch path; they are required to agree.

## Sample maps

| Map | Terrain |
|---|---|
| `maps/Terrain_Test_small.json` | Alpine Forest, 5×5 chunks of 256, textures and grass on, smooth terraces with strata bands |
| `maps/Terrain_Test_small2.json` | Rocky Mountains, 5×5 chunks of 256, textures and grass on, natural look, baked texture paint on 13 chunks |
| `maps/Terrain_Test_medium.json` | Desert Canyon, 9×9 chunks at `mesh_scale` 2 (chunk size 512), blocks with a height palette |
| `maps/Terrain_Test_medium2.json` | Desert Canyon, 9×9 chunks at `mesh_scale` 2, sharp terraces with a height palette |
| `maps/Topdown_example.json` | Low Poly Valley, 11×11 chunks, `flat_mode` |
| `maps/BigWorld_streaming_test.json` | Grassy Hills with sculpt offsets, used with Big World streaming |

`tools/generate_noise.py` and `tools/generate_tilemap.py` are unrelated to terrain: the first writes a 3-D noise volume to `assets/noise_3d.bin`, the second builds a tile map from a level's brushes.

## Tests

| File | Covers |
|---|---|
| `tests/engine/test_terrain_style.py` | Terracing, layer weights, look options (headless) |
| `tests/engine/test_terrain_csg.py` | AABB cuts |
| `tests/engine/test_terrain_kernel_equivalence.py`, `tests/engine/test_block_mesh_equivalence.py` | Optimised kernels against frozen references (`tests/helpers/block_mesh_reference.py`) |
| `tests/engine/test_terrain_appearance.py` | Terraced collision, grass placement, save/load |
| `tests/engine/test_terrain_stamp.py`, `test_terrain_stamp_oracle.py` | Stamp records, paint files, an independent compositing oracle |
| `tests/engine/test_terrain_set_data.py`, `test_terrain_set_paint.py`, `test_terrain_weld.py`, `test_terrain_biome_blend.py` | Several terrains: level keys, per-terrain paint, welding, biome blend |
| `tests/engine/test_terrain_strata.py`, `test_terrain_sculpt_dabs.py`, `test_terrain_sculpt_save.py` | Strata walls, sculpt dabs, `sculpt_tiles` round trip |
| `tests/engine/test_terrain_load_hardening.py`, `test_heightmap_image_loading.py`, `test_terrain_without_context.py` | Damaged records, image import, construction without GL |
| `tests/renderer/test_terrain_table.py` | `TerrainTable` against the frozen per-chunk pipeline in `tests/helpers/terrain_reference.py` |
| `tests/renderer/test_terrain_defaults.py`, `test_terrain_sculpt_sampling.py`, `test_terrain_streaming_cull.py` | Defaults, batched sculpt sampling, streaming and culling (`gl`) |
| `tests/visual/test_terrain_heightfield_parity.py`, `test_terrain_seamless_normals.py`, `test_terrain_textures.py`, `test_terrain_appearance_render.py`, `test_terrain_grass.py` | Rendered output on a real GL context |
| `tests/editor/test_terrain_panel_layout.py`, `test_terrain_sculpt_cursor.py`, `test_terrain_stamp_editing.py`, `test_grass_controls.py`, `test_hierarchy_terrain_double_click.py`, `test_terrain_brush_bar.py` | The panel, the brush bar and the 3D brush |
| `tests/editor/test_multi_terrain_editor.py`, `test_brush_to_terrain.py`, `test_terrain_resize.py`, `test_terrain_selection.py` | Several terrains in the editor, Convert To > Terrain, the resize handles, selection |
| `plugins/bigworld/tests/test_bigworld_terrain_stream.py` | Big World terrain streaming |
| `tests/performance/test_terrain_kernel_benchmark.py`, `test_block_mesh_benchmark.py`, `test_heightmap_loading_benchmark.py` | Opt-in benchmarks |

`tests/helpers/terrain_reference.py` is a frozen port of the pre-`TerrainTable` pipeline (CPU chunk mesh builder, the old pass-through vertex shader, per-chunk residency/visibility/LOD logic). Parity tests compare the live engine against it and it must not be "fixed". See [Testing and CI](https://github.com/ViciousSquid/Fio/wiki/Testing-and-CI) for how to run each tier.
