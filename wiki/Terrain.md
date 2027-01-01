> Applies to Fio 4.0.

# Terrain

A map can carry up to 64 procedural heightfield terrains. Each one's shape is a pure function of world position (a seeded Perlin-noise biome, plus an optional heightmap image, sculpt offsets and box cut-outs), so nothing but the parameters is stored in the map file. Terrains that touch are **welded** into one surface: no step, crease or crack where they meet, and their biomes blend into each other across the join. At run time each terrain is cut into square chunks; each resident chunk holds one height grid that the renderer draws on the GPU and that collision interpolates, so the player stands on exactly the surface that is on screen.

| Concern | Owner (in Fio's source) |
|---|---|
| Height function, sculpt, heightmap, cuts, paint, grass, detail levels, welding, several terrains | `engine/fio-sim/src/terrain/` |
| Paint files (`<map>.paint`) and stamp import/export | `engine/fio-format/src/terrain_stamp.rs` |
| Editor panel | `app/fio-app/src/terrain_edit_ui.rs` |
| Brush bar, sculpting and stamping in the 3D view | `app/fio-app/src/terrain_brush.rs` |
| Drawing | `app/fio-app/src/terrain.rs`, `passes/terrain.rs` |

Names written as `Terrain.something` further down are 3.6's; the numbers and rules beside them hold in 4.0, whose terrain gives the same heights.

## Terrains in a map

A map has no terrain, one, or several, up to `MAX_TERRAINS` = 64. Together they may cover at most `MAX_TOTAL_CHUNKS` = 65,536 chunks (each one is also held to 128 × 128 on its own); a terrain past the budget is left out on load with a console message.

- **One is edited at a time**, the *active* terrain: the Terrain Editor, the brush bar, sculpting and paint all work on it. Selecting a terrain anywhere makes it the active one.
- **Each has an id**, a UUID kept in its record ([Stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs)). Two records with the same id (a copied record) get a new id on load. A terrain may also have a `name`; without one the editor calls it "Terrain N (Biome)".
- **Terrains may not overlap, unless one is on top.** The editor refuses an addition, a resize or a move that would make two overlap. Where a hand-edited map has overlapping terrains, the first in the list wins.
- **A terrain on top of another** (*new in 4.0*). Right-click a terrain's row > **Add Terrain on Top**: a second one, raised, over half of the first. Move and resize it as you like. Any terrain can be put on top with **On top** on the Terrain Editor's Place tab (`stacked` in its record). Where two cover the same place, the higher ground is the one walked on. It isn't joined to what it touches, and its cliffs go down to the foot of the terrain below. There is no room between the two: it is a plateau, not a bridge. 3.6 ignores `stacked`, and the first in the list wins there.
- **Strata walls are solid** (*new in 4.0*). They stop the player, monsters, props and shots from outside, down to their foot. Turn **Solid** off and the ground and its walls both let everything through.
- **Ways up.** Use a ramp-shaped brush against the cliff, or cut steps with [Subtract](#csg-subtraction). `maps/Terrain_Stacked_Test.json` has both, from the ground outside to the top of the upper terrain.
- **Touching terrains weld**. Two terrains touch when an edge of one lies on an edge of the other along part of its length; a group of terrains that touch, directly or through one another, is welded. Near a join a point's height is the weighted mean of every member's own surface there, so both sides read the same surface. Height, colours, texture layers and grass cross-fade across the join along a meandering line seeded by the terrains' ids, the same every time. A terrain that is disabled, or drawn as `blocks`, is welded to none.
- **Blend width.** How wide the cross-fade is, in chunks: the whole transition, half on each side of the join. Set it on the Terrain Editor's Place tab, **Join width** (0.25 to 8, default 2). Where two members disagree, the widest in the group is used on both sides.
- **Snap to neighbour.** A terrain added, converted or resized to within an eighth of a chunk of a neighbour's edge is moved onto it, so the two weld.
- **Collision asks all of them**: the terrain whose bounds hold the point answers.

In the map file the first terrain is `terrain_data`, as it always was, and the others are the list `additional_terrains`, written only when there are others (see [Storage in the map](#storage-in-the-map)).

## Using it

| Action | How |
|---|---|
| **Make the first terrain, or open the editor** | **Tools > Terrain Generator…**, or the **Terrain** button on the toolbar. With no terrain, one is made with seed 42. The editor opens as an overlay in the Properties dock; the button at its top left pops it out into a window of its own and back |
| **Make a terrain from a brush** | Right-click a brush in a 2D view > **Convert To > Terrain**. The new terrain covers the brush's XZ footprint in whole chunks, centred on the brush, with its lowest point on the brush's floor; the brush is removed. One undo step. Not offered for a locked brush |
| **Add a terrain beside another** | Scene Hierarchy, right-click a terrain > **Add Terrain Beside** > **West (-X)**, **East (+X)**, **North (-Z)** or **South (+Z)**. The new terrain has the same size and look (not its sculpt, paint, cuts, heightmap or name) and is welded to the first. One undo step |
| **Select a terrain** | Click its row in the Scene Hierarchy; **Shift+click** it in the 3D view (when it is what the ray meets first) or in the Top view |
| **Resize it** | The eight handles in the 2D views, or the Terrain Editor's **Place** tab |
| **Sculpt or stamp it** | Scene Hierarchy, right-click a terrain > **Sculpt/Stamp**. See [Sculpting and stamping](#sculpting-and-stamping) |
| **Edit its settings** | Double-click its row, or right-click > **Edit Terrain...**. The list at the top of the editor switches between the map's terrains |
| **Lock it** | Right-click > **Lock** / **Unlock**. A locked terrain is not picked in the 3D view, shows no resize handles, cannot be sculpted, and its editor does not open, as with a locked brush. Saved as `lock` |
| **Name it** | Right-click > **Rename...** (up to 128 characters; empty for none) |
| **Delete it** | Right-click > **Delete Terrain**. The others stay. One undo step |
| **Hide it in the editor** | The `terrain` class in the View filters (see [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)). Terrains are always drawn in Play |
| **Cut a hole** | Select a plain axis-aligned box brush and run CSG Subtract with no target brush; the box is subtracted from the active terrain (see [CSG subtraction](#csg-subtraction)) |

The Scene Hierarchy has a **Terrain** section with one row per terrain. In the 2D views the Top view draws each terrain's bounds as a brown rectangle with its chunk grid and the label `TERRAIN` (`TERRAIN (∞)` when the bounds span more than 100000 chunks); Front/Side views draw a height profile through the centre of each terrain. A solid terrain is outlined with a solid line, a non-solid one with a dashed line.

### Resizing

Drag these in the 2D views. A map whose terrain 3.6 resized with them (`height_rect`, `height_gain`, `height_bias`) loads and looks the same.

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

Choosing a biome also resets the texture layers' heights to the biome's own. A terrain's biome is saved with it as `custom_biome`, with whatever the Shape tab changed.

### Sculpt offsets

Sculpting is stored as height offsets on a grid of 4 units (`sculpt_grid_resolution`); grid point `(gx, gz)` is at world `(gx * 4, gz * 4)`, not relative to the terrain's offset. Between points the height is interpolated; missing points are 0.

| Tool | Effect |
|---|---|
| Raise, Lower | Adds `strength * (1 - d/radius)²` to every grid point within `radius`; Lower takes it away |
| Smooth | Moves each point toward the mean of itself and its four neighbours by `strength * (1 - d/radius)` |
| Flatten | Multiplies each stored offset by `1 - strength * (1 - d/radius)`; offsets below 0.01 in magnitude are deleted |
| Clear Sculpt | Removes every offset |

### Heightmap overlay

A heightmap image is read as greyscale, black 0 to white 1, and stretched over the terrain's bounds (columns along X, rows along Z) and sampled bilinearly; points outside the bounds get no contribution.

| `heightmap_blend` | Contribution added in step 4 |
|---|---|
| `'additive'` (default) | `(pixel - 0.5) * heightmap_strength` |
| `'replace'` | `base_height + pixel * heightmap_strength + offset_y - procedural`, i.e. the image replaces the procedural height |

`heightmap_strength` defaults to 100.0. The pixel array itself is saved in the map (`heightmap_blob`), not the image path.

A 16-bit greyscale image keeps all its 65,536 shades (*new in 4.0*; 3.6 reads 256). With 256, a high mountain has visible steps.

**Exporting** (*new in 4.0*): **Export…**, beside **Load Image…**, saves the ground as it is now as a heightmap, also called a height sheet or heightfield: a 16-bit greyscale PNG, black at the lowest point and white at the highest. Sculpting, cuts and steps are in it; grass, paint and other terrains are not. There is a pixel for every 4 units (the sculpt grid), up to 4097 a side. The Console then says how high black and white are, and the **Strength** that gives the same hills again: load it with that and **Blend: Replace**, on a terrain without sculpting.

### CSG subtraction

`Terrain.csg_subtractions` is a list of world-space boxes `[min_x, min_y, min_z, max_x, max_y, max_z]`. Because the terrain is a heightfield, a cut can only lower the surface: a sample inside the box's XZ footprint whose current height is strictly between `min_y` and `max_y` is lowered to `min_y`.

`Terrain.subtract_aabb(min_corner, max_corner)` adds a cut and returns `False` (adding nothing) when the box has no volume, does not overlap the terrain bounds in XZ, or is already present. The editor calls it from the CSG Subtract operation when there is no target brush and the selected brush is a plain axis-aligned box (`brush_geometry.is_plain_aabb_brush`); a brush with custom convex geometry shows the toast "Terrain CSG requires a plain axis-aligned box brush" and is not applied to the terrain. There is no API or UI to remove a single cut other than undo.

A cut is a box with a level floor, so a way up is made of steps: one box for each, 16 units higher than the last. A cut into a strata wall leaves the wall's foot where it is, unless it goes deeper than the foot. Cut the upper terrain and the lower one separately, or one box through both.

### Texture paint and stamps

Paint is baked into the terrain: each painted chunk owns one RGBA8 map of `TERRAIN_PAINT_RESOLUTION`² = 256×256 texels, blended over the ground colour by its alpha.

- A **stamp** is a record `{id, texture, x, z, radius, angle, feather, opacity}` (`feather` and `opacity` are clamped to 0..1, `id` defaults to a new one, the texture path uses forward slashes). The stamp is an ellipse-in-square footprint of the source image, centred at `(x, z)`, rotated by `angle` radians, with a smoothstep edge over `radius * feather` world units.
- `paint_stamps` keeps the records so the editor can select and move them. Their baked result is what is drawn and what the game loads.
- `texture_paint_base` is the paint no stamp record owns (free paint, or all the paint of a map saved before stamp records existed). A chunk's paint is the base composited with every stamp over it, in placement order.

The chosen stamps are ringed in the 3D view.

**Paint files**. A saved map keeps its terrain paint beside it in `<map name>.paint` (minified JSON), not in the map's own JSON: the baked paint, the paint no stamp owns, and the placed stamps. It is a delta over the map: whoever loads the map (the editor, or 3.6's players) lays the paint file over the map's terrains. A map without its paint file is the same map with unpainted ground.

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

How the ground looks is the record's `appearance`. Every field is held to its range on load and after every change, so bad map data cannot break the picture.

| Field | Default | Range / values | Meaning |
|---|---|---|---|
| `preset` | `'natural'` | preset key or `'custom'` | Name of the preset the options came from |
| `terrace_mode` | `'none'` | `none`, `smooth`, `sharp`, `blocks` | Shape of the surface; changes collision too |
| `terrace_step` | 12.0 | 1..200 | Terrain-space height of one step / block level |
| `terrace_ramp` | 0.35 | 0.05..1 | Share of each step spent on the riser (`smooth`, `sharp`) |
| `block_size` | 16.0 | 2..128 | Terrain-space footprint of a column (`blocks`) |
| `skirt` | True | bool | `blocks`: solid side walls at the terrain edge |
| `strata` | True | bool | Smooth terrain: cliff walls of rock strata at the terrain's edge (the edge of the world). The top layer is the ground's own (grass, sand, snow) and fades into the rock over the next (3.6 has brown earth there). In `blocks` mode `strata_blocks` says instead |
| `strata_blocks` | False | bool | *New in 4.0.* `blocks` mode: the same rock down the terrain's sides, laid block by block and upright. It takes the place of `skirt`'s plain sides. Shown in `maps/Terrain_Test_medium.json`; 3.6 ignores it |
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
| `fixed_lighting` | False | bool | The **Own sunlight** switch. On: the terrain's own fixed sun, fill and sky light. Off: lit by the map's ambient and lights, exactly as a brush is |

Lengths given in terrain space (`terrace_step`, `block_size`, `band_height`, `grid_size`) are multiplied by `mesh_scale` before use.

- Changing an option makes the preset *Custom*, except the three texture-layer options.
- Presets: `natural`, `voxel_blocks`, `retro_tiles`, `painted_strata`, `island_terraces`, `canyon_strata`.
- Changing a palette's colour, or how many it has (2 to 8), makes a copy of it for this terrain.

**Terracing** (`terrain_style.terrace_heights`): for `smooth` and `sharp`, each step of height `step` is flat for `1 - ramp` of its span and climbs to the next level over the remaining `ramp` (smoothstep for `smooth`, linear for `sharp`); the result is continuous. `blocks` samples the height at the centre of the `block_size` cell containing the point and floors it to whole steps.

**Texture layers**: with **Textures** (`use_textures`) on and `color_mode == 'natural'`, `terrain.frag` blends `sand.jpg`, `grass.jpg`, `rock.jpg` and `snow.jpg` from `assets/textures/terrain/` by normalised height (a partition of unity built from three smoothsteps, mirrored in `terrain_style.layer_weights`), with rock on steep ground. A boundary at ≤ 0.001 or ≥ 0.999 is pushed off the range so that layer never appears. The height range used for normalisation is estimated once from a 48×48 sample grid over the authored bounds (`Terrain._layer_height_range`) and cached until the whole terrain's shape changes; sculpting does not move the layers. Textures repeat every `Terrain.TILING_SCALE` = 64 world units. Without textures the ground uses the biome `color_gradient`, normalised per chunk by that chunk's own height range.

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
| `solid` | bool | true | Things stand on it, and its strata walls stop them |
| `stacked` | bool | none | *New in 4.0.* It lies on top of the terrains it covers |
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

While the editor previews a Big World "fill world with terrain", saving writes the *authored* bounds and `enabled` flag, never the widened preview.

**Validation** checks `terrain_data` and every record of `additional_terrains` before a map loads: the seed, number fields, string, object and list fields, the custom biome's numbers, `sculpt_offsets` triples, `csg_subtractions`, and that `additional_terrains` is a list of at most 63 records with string ids.

**Undo**: *in 4.0* everything is an undo step, one per gesture: adding, deleting and renaming a terrain, every panel change, each sculpt stroke, paint drag, stamp move and cut.

## Editor panel

The panel edits the active terrain. *New in 4.0:* it has four tabs down its left edge where 3.6 had seven. The bars in a tab fold when clicked, and a folded one says what it holds. A setting shows only while it does something: *Block size* with Blocks, *Palette* when the colours come from one. A line at the foot shows the chunks in view, those culled, the triangles drawn and the terrain's short id. The ground is rebuilt in the background.

**At the top**

| Control | What it does |
|---|---|
| The list | The map's terrains. Choosing one makes it the active terrain: every tab, and the brush bar, is then about that one |
| **Sculpt/Stamp** | Starts or stops the brush in the 3D view ([Sculpting and stamping](#sculpting-and-stamping)) |
| **•••** | *Wireframe* (draws the terrain as lines; the view's alone, not saved in the map), *Plain grey* (`flat_mode`), *Keep this window on top*, *Rename...*, *Redraw* (builds the ground shown again) and *Reset to Defaults* (the default biome, textures on, grass on, bounds −2..2 and `chunk_size` 256) |

**Shape**: what makes the ground.

| | Controls |
|---|---|
| | *Biome* with its colours, *Seed* (0..999999) and *Randomise*, *Lowest ground* (`base_height`, −500..500), *Height range* (`height_scale`, 10..500) |
| Hills | *Scale* (0.001..0.05), *Strength* (0..1.5) |
| Mountains | A switch; *Scale* (0.001..0.05), *Strength* (0..2), *Sharpness* (0..1) |
| Valleys | A switch; *Scale* (0.001..0.02), *Depth* (0..1) |
| Plateaus | A switch; *Scale* (0.001..0.02), *Strength* (0..1.5), *Flatness* (0..1) |
| Heightmap | *Load Image…* (png, jpg, bmp, tga, webp, gif), *Export…* (16-bit greyscale PNG), *Clear*, *Strength* (1..2000), *Blend* (Add / Replace). The last two are saved with the image, so they show once one is loaded |

A lower *Scale* makes the hills larger and further apart.

**Look**: one control per `appearance` option.

| | Controls |
|---|---|
| | *Style* (the six presets, plus *Custom*) |
| Ground | *Colours from* (Biome, Palette, Bands). With Biome, *Textures*; with the others, *Palette*, its two to eight colours with −/+, and *Band height*. A bar shows sand, grass, rock and snow from the lowest ground to the highest: drag the handles between them. *Use the Biome's Layers* puts them back. *Blend*, *Rock on slopes*. The bar stays without textures while the grass follows it |
| Steps | Off, Smooth, Sharp or Blocks; *Step height*; *Slope share* (Smooth, Sharp); *Block size* and, without strata, *Solid sides* (Blocks) |
| Details | *Contour lines* and *Line width*, *Tile grid*, *Tile variation* and *Tile size*, *Cliffs* and *Cliff stripes*, *Shrubs*, *Patches* |
| Strata | A switch for the walls of rock layers at the terrain's edge; *Layers* (4..80). With Blocks the rock is laid in blocks (`strata_blocks`), and is off until switched on |
| Shading | *Smooth*, *Own sunlight*, *Light bands*, *Colour depth* |

**Grass**: a switch, *Height*, *Density* (a percentage of the default 0.02), *Colour* / *Match Ground*, *Tips* / *Auto*, *Grows between* (the lowest and highest ground it grows on) / *Follow Texture Layers*.

**Place**: *Size* (1×1 to 11×11 chunks, and *Double* for twice as far each way), *Edges* (each edge's own chunk, −20..20), *Scale* (1x to 16x), *Position* (X and Z −10000..10000, Y −2000..2000), *Join width* (0.25..8 chunks), *On top*, *Solid*. Big World's "Fill world with terrain" owns the size while it is on.

3.6's *Vertices per Chunk* is gone: it changed nothing, there or here. A map keeps its `base_resolution`.

## Vertices, edges and faces

*New in 4.0.* The **Vertex**, **Edge** and **Face** tools work on a terrain as on a brush. Select a terrain (click it, or its row in the Scene Hierarchy), then press `3`, `4` or `5`, or use the buttons over the 3D view. The Terrain Editor needn't be open.

- **Handles** show round the pointer. They are as far apart as the grid (`[` and `]`), but no closer than a block, or than the ground is drawn.
- **Drag** one up or down. With Snap to Grid it stops at the grid's heights. The Console tells the height when you let go.
- **Vertex** makes a peak or a dip, **Edge** a ridge or a ditch, **Face** a flat top with sloping sides. With Blocks a face goes straight up or down.
- **Shift+click** adds more, or takes one away. They all move together.
- **In the Top view** a click chooses; drag from the Front or Side view, or in 3D.
- **Delete** takes the sculpting away under those chosen. **Esc** or a right click cancels a drag.

They only go up and down: a terrain has one height at each place, so it can't have an overhang. What they change is the sculpt, so *Clear Sculpt* clears it too. A locked terrain has no handles.

## Sculpting and stamping

Sculpting and stamping start from a terrain's right-click menu in the Scene Hierarchy: **Sculpt/Stamp** (checked while on). It selects the terrain, makes it the active one and turns on the 3D brush. Choosing the entry again or selecting something else stops it; **Esc** clears a stamp selection, or with none stops it. A locked terrain cannot be sculpted. The brush is never active in Play. While it is active the cursor becomes a cross and an orange circle shows the brush footprint where the mouse ray hits the terrain.

**The brush bar** runs across the top of the 3D view while the brush is active. None of its controls take the keyboard focus, so the 3D view's keys keep working while a slider is dragged.

| Control | Range / default | Effect |
|---|---|---|
| Mode word (**Sculpt** / **Stamp**) | | A click switches between sculpting and stamping |
| Sculpt tool (**Raise ▾**) | Raise / Lower / Flatten / Smooth | Its menu, or the mouse wheel over it, picks the tool. Sculpt mode only |
| Stamp thumbnail | | Stamp mode only: the texture a click will stamp (the Asset Browser's selection) |
| **Size** | 8..512, default 64 | World-space *diameter*; the radius passed to the terrain is half of it |
| **Intensity** (Sculpt) | 1..200, default 20 | How strongly each tool works |
| **Intensity** (Stamp) | 0..100 %, default 100 | Stamp opacity |
| **Feather** (Stamp) | 0..100 %, default 25 | Stamp edge softness |
| **⋯** | | **Clear Sculpt**, **Clear Texture Paint** (one undo step), **Import Stamp…**, **Export Stamp…** for the active terrain |

| Key | Effect |
|---|---|
| `[` / `]` | Shrink / grow the brush by a factor of 1.25 |
| `Shift+[` / `Shift+]` (or `{` / `}`) | Lower / raise the intensity (sculpt strength, or stamp opacity by a tenth) |

Mouse in the 3D view while the brush is active:

- **Sculpt**: pressing applies the tool at the hit point. *In 4.0* dragging makes a ridge no higher than one click would; the whole stroke is one undo step.
- **Stamp**: left click bakes the texture selected in the Asset Browser as a new stamp (radius = brush radius, the bar's opacity and feather, angle 0). The texture is stored relative to the project root when it lies inside it. With no texture selected a toast asks to select one. *In 4.0* a drag lays stamps a radius apart. Each click or drag is one undo step.
- **Select stamps**: Shift+click a stamp adds it to the selection; Shift+click a selected stamp (without dragging) removes it; Shift+click empty ground clears the selection.
- **Move stamps**: press on a selected stamp and drag; all selected stamps move together and the drag is one undo step. Arrow keys nudge the selection by one grid step of the active 2D view (16 units when its grid is hidden), ×5 with Shift, Up/Down along −Z/+Z, snapping the first selected stamp to the grid when the grid is visible; a run of key repeats within 350 ms is one undo step.

## How it is drawn

The ground is cut into chunks, each a grid of heights. A chunk is drawn with fewer triangles the farther it is:

| Distance to nearest point | Quads per side |
|---|---|
| < 4608 | 48 |
| 4608 – 6144 | 32 |
| 6144 – 8192 | 16 |
| ≥ 8192 | 8 |

Chunks are built in the background. Chunks out of view, or past the cull distance, are not drawn. On a [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) map only those near the camera are kept.

With [full lighting](https://github.com/ViciousSquid/Fio/wiki/Renderer#simple-and-full-lighting), under a sky, terrain is shaded like any other surface. How far off it keeps its finer shapes, and how much grass it has, goes by the level of quality.

## Collision

| What | How it meets the terrain |
|---|---|
| The player | Stands on the surface when the terrain is **Solid**. There is no sideways collision with steep ground |
| Physics bodies ([Physics](https://github.com/ViciousSquid/Fio/wiki/Physics)) | Rest on the same surface |
| Monsters | *New in 4.0.* Stand on the surface when the terrain is **Solid**, and walk up and down it. They climb what the player can stand on; steeper ground stops them as a wall does |
| Shots, projectiles and sight | *New in 4.0.* A hill stops a shot, and hides who is behind it |

*In 4.0* collision always uses the exact height function; 3.6 used the grid it had drawn, which could be coarser.

## Sample maps

| Map | Terrain |
|---|---|
| `maps/Terrain_Test_small.json` | Alpine Forest, 5×5 chunks of 256, textures and grass on, smooth terraces with strata bands |
| `maps/Terrain_Test_small2.json` | Rocky Mountains, 5×5 chunks of 256, textures and grass on, natural look, baked texture paint on 13 chunks |
| `maps/Terrain_Test_medium.json` | Desert Canyon, 9×9 chunks at `mesh_scale` 2 (chunk size 512), blocks with a height palette and blocky strata walls |
| `maps/Terrain_Test_medium2.json` | Desert Canyon, 9×9 chunks at `mesh_scale` 2, sharp terraces with a height palette |
| `maps/Terrain_Stacked_Test.json` | *New in 4.0.* A terrain on top of another, both blocks with strata walls. Two ways up: ramp brushes, and steps cut with Subtract |
| `maps/Topdown_example.json` | Low Poly Valley, 11×11 chunks, `flat_mode` |
