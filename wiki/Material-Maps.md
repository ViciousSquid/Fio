> Applies to Fio 3.6.0.0.

# Material Maps

The [HD_High renderer](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer) shades every surface physically, so each texture needs more than its colour picture: a **normal map** (surface relief and height) and a **material map** (ambient occlusion, roughness, metalness and emission). This page covers the files, the parameters that tune them, how Fio makes them when a texture has none, the tool that bakes them, and the report that shows where each texture's maps come from. Classic does not use them.

The colour picture itself is never changed, renamed or resized.

## The files

Beside a texture `<name>.<ext>` there can be up to three files:

| File | Contents |
|---|---|
| `<name>_n.<ext>` | Normal map in tangent space, OpenGL convention (+Y, green, is up). The surface **height** is in the alpha channel (255 is highest). |
| `<name>_m.<ext>` | Material map: **R** ambient occlusion, **G** roughness, **B** metalness, **A** 1 − emission (255 is not emissive). |
| `<name>.mat.json` | The texture's parameters (the "sidecar"), below. |

- `<ext>` for the maps is `png`, `webp` or `jpg`, looked for in that order. The maps have the texture's resolution.
- A normal map saved as `jpg` has no alpha channel and so no height; a separate greyscale `<name>_h` height map can supply one. Without a height there is no parallax.
- Files whose names end in `_n`, `_m`, `_h` or `_e`, and `.mat.json` files, are companions: Fio never treats them as textures of their own.
- HD_High uses the maps only when both `_n` and `_m` are there.

### Which textures get maps

| Kind | Maps |
|---|---|
| Surface textures (anything under `assets/textures`, including `terrain/` and `decals/`, and model textures) | Yes. |
| Tool textures: `nodraw*`, `trigger*`, `clip*`, `gravity*`, everything under `tools/` and `Dev/`, `default.png`, `black.jpeg` | No: flat on purpose (flat normal, no occlusion, fully rough, not metal, not emissive, no parallax). See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures). |
| `water_normal.png` (already a normal map), light cookies (`cookies/`), effect sprites (`effects/`), GIFs | No: not surfaces. An animated GIF with a `.mat.json` beside it is the exception: it gets maps, made from its first frame, while its frames still play over them. That is how an LED wall glows (see `led_smoke.mat.json`: `emission_threshold` -1 makes every texel emit). |

## The sidecar: `<name>.mat.json`

A JSON object. Every key is optional; a missing key takes its default.

| Key | Default | Used by | Meaning |
|---|---|---|---|
| `height_strength` | 1.0 | generator | How steep the normal map's slopes are for a given height difference. |
| `invert` | `false` | generator | `true` when dark means high (dark rivets on a pale plate). |
| `detail` | 0.6 | generator | Weight of the fine grain against the broad shapes in the height: 0 only the large shapes, 1 only the fine grain. |
| `roughness_base` | 0.7 | generator | Roughness of a texel of average brightness. |
| `roughness_range` | 0.25 | generator | How far brightness and local contrast swing roughness either way: darker and busier texels are rougher, highlights smoother. |
| `metal` | 0.0 | generator | Metalness, constant over the texture (0–1). |
| `emission_threshold` | `null` | generator | `null`: nothing emits. Otherwise the brightness (0–1, measured on the brightest colour channel) above which a texel emits. |
| `emission_mask` | `null` | generator | File name of a greyscale mask beside the texture (white emits), used instead of the threshold when it names a readable image. |
| `ao_strength` | 1.0 | generator | How much the cavities darken the occlusion channel; 0 for none. |
| `emission` | 1.0 | renderer | A gain on the map's emission. |
| `parallax` | 1.5 | renderer | Depth of the relief in world units for parallax mapping; 0 for none. For maps beside a texture whose sidecar is missing or has no `parallax`, HD_High uses 1.0 if there is a height, else 0. |

`emission` and `parallax` are read by the renderer, so changing them needs no rebuild. The others change what the generator makes.

Maps baked by the tool also have a `"generated"` block in the sidecar: the generator version, the SHA-256 of the source picture and of the parameters. Maps beside a sidecar **without** that block (or with no sidecar at all) count as **hand-made**, and nothing in Fio ever overwrites them.

Example, a metal panel with glowing lights:

```json
{
  "metal": 0.8,
  "roughness_base": 0.35,
  "emission_threshold": 0.9,
  "parallax": 0.5
}
```

## Where a texture's maps come from

| Source | How |
|---|---|
| **Hand-made** | `_n` and `_m` beside the texture, made by a person. Used as they are. |
| **Generated (committed)** | Baked beside the texture by `tools/make_material_maps.py`, tunable in the sidecar. The stock textures have these. |
| **Generated at load** | No maps beside the texture: Fio makes them from the picture with the default parameters, and keeps them in a cache: at startup for the stock textures and while a map loads for its textures, with the startup splash and the loading panel saying so ("Generating materials 2/5: ship-panel"; one load in twelve, "Reticulating splines"), or else when HD_High first draws it. Correct, but the first load pays for it, the result cannot be tuned, and it gets no parallax (a guessed height is not worth relief). |

### Generation at load: worker thread and cache

- **Ahead of time.** At startup Fio makes the maps every stock texture under `assets/textures` is missing, and opening a map (including a level change in Play) makes those its brushes' textures are missing, before the map is drawn. Each texture is named on the splash or the loading panel as it is made. Only textures with no maps beside them and none in the cache are made, so after the first time there is nothing to do and nothing is shown (`material_maps.prepare`).
- Making maps is NumPy and file work only, so it runs on a pool of two worker threads (`fio-materials`); no OpenGL happens off the drawing thread. A surface is drawn flat until its maps are in.
- Decoding and uploading are spread out: at most two textures' maps are uploaded a frame, so a texture coming into view never stalls the frame.
- The cache is `$FIO_MATERIAL_CACHE` when that environment variable is set, otherwise `cache/materials` in Fio's per-user data folder, never the install folder. The cache is disposable and per machine; deleting it only means the maps are made again.
- Each pair is stored as `<key>_n.png` and `<key>_m.png`, where the key is a SHA-256 of the picture's content, the parameters and the generator version. The same picture used under two names is made once; an edited picture gets new maps.
- Files are written through a temporary file and renamed, so two Fio processes loading the same level never read a half-written map. A picture that cannot be read, or a cache that cannot be written, leaves the surface flat; nothing fails.

## Baking maps: `tools/make_material_maps.py`

```text
python tools/make_material_maps.py [--root assets] [--only GLOB] [--force] [--check] [--report]
```

For every surface texture under `<root>/textures` (the root folder, `terrain/`, `decals/` and any other folder of surfaces) and every image beside the models in `<root>/models`, it writes beside the texture:

- `<name>_n.webp` and `<name>_m.webp`, both lossless WebP, so what the renderer reads is exactly what the generator made;
- `<name>.mat.json`, the parameters used plus the `"generated"` block.

| Option | Effect |
|---|---|
| `--root DIR` | The assets folder (default `assets`). |
| `--only GLOB` | Only textures whose name or path matches, for example `--only 'terrain/*'`. Repeatable. |
| `--force` | Rebuild generated maps even when they are current. Hand-made maps are still left alone. |
| `--check` | Write nothing; exit non-zero naming every surface texture that lacks maps or whose generated maps are stale. The test suite uses this. |
| `--report` | Write nothing; list every texture with its status. |

- Parameters come from the texture's sidecar when it has one, so hand-tuning survives: edit the numbers, run the tool again, and only that texture is rebuilt.
- A texture with no sidecar starts from a small table of guesses keyed by its name (`HEURISTICS` in the tool), for example near-mirror wet decals and no parallax on any decal.
- Generated maps are current when the picture, the parameters and the generator version all match; current maps are skipped unless `--force`.
- Tool textures, cookies, effect sprites and `water_normal.png` are skipped. Textures embedded in `.glb` models are out of reach.
- The output is deterministic: the same files on every run.

To tune a texture: run the tool once so it has a sidecar, edit the sidecar, run the tool again with `--only` and that texture's name, and look at it in HD_High.

## Tools > HD Readiness Report

**Tools > HD Readiness Report...** lists every texture the open map uses and where its HD material maps come from. It looks at the brushes' faces, the decals and, when the map has terrain, the terrain's four layers.

| Column | Contents |
|---|---|
| **Texture** | The texture's path under `assets/textures`. |
| **Material maps** | One of the statuses below. |
| **Used by** | `brush`, `decal`, `terrain`. |

| Status | Meaning |
|---|---|
| **Generated at load (cached)** | No maps beside it: made when the map loads. Bake it with the tool to tune it and to spare the first load. |
| **Texture not found** | The file is not there. |
| **Generated maps (committed)** | Baked by the tool and beside the texture. |
| **Hand-made maps** | Maps beside it with no `"generated"` block. |
| **Tool texture (flat)** | Flat on purpose. |
| **Not a surface (no maps)** | Never gets maps (cookies, effects, GIFs without a sidecar). |

The rows are in that order, so the textures that most want attention come first; a line above the table counts each status.

## Known limits

- The normal and metallic-roughness textures inside GLB materials are not read; a model's base-colour texture gets generated maps instead. GLB roughness and metalness factors, and an MTL's `Pr`, `Pm` and `Ke`, are used.
- Decals are drawn by the classic decal program and do not use material maps in HD_High.
- The block-mesh terrain and the grass are drawn as Classic draws them.

## How it works

- `engine/material_maps.py`: the formats, which textures get maps, the generator (`generate`), the sidecar, the status of a texture, and the cache (`ensure_cached`, `cache_dir`). Pure NumPy and Pillow, with no OpenGL or Qt.
- `engine/renderer/hd_high/environment.py`: how HD_High finds, generates, decodes and uploads a texture's maps (`_material_for`).
- `tools/make_material_maps.py`: the baking tool; tested by `tests/tools/test_material_maps.py`.
- `editor/hd_readiness.py`: the report.

See also: [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight), [Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing), [Decals](https://github.com/ViciousSquid/Fio/wiki/Decals).
