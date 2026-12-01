# Fio engine layout

How a frame gets from the authored map to OpenGL. The world is authored as
Python objects, turned into NumPy tables once when something changes, and
drawn from those tables in a few calls per mesh, material or run. Python is
the orchestration layer; it walks rows one at a time only where listed under
[Where Python still walks rows](#where-python-still-walks-rows-and-why).

## One frame

| Stage | What it holds | How it stays cheap |
|---|---|---|
| 1. Authored world | Brushes as dictionaries; Things (lights, models, monsters, effects); triggers and the I/O connections between them | Read only when a change is recorded. The change journal names the object, so one row is resolved again, not the map. |
| 2. Logic thread | `RenderTable`, `EntityTable`, `MoverTable`, `MonsterTable`; the spatial grid's batched wall and ground queries | Each table carries version counters. Nothing moved means nothing is published again. |
| 3. Renderer, prepare | Frustum, occlusion cells and portals as arrays; rows sorted into runs by render key; one instance stream per pass; the geometry store (vertex pages and a transform slot per angled mesh); light rows in one uniform buffer | Buffers are uploaded only where rows changed. A still frame uploads nothing. |
| 4. OpenGL | Instanced draws for boxes, models and sprites; multi-draws per page for angled brushes; shadow maps kept until their casters change; post-processing as fullscreen passes | State changes are shadowed (`gl_state`), so a bind that is already in place is not sent. |

## The tables

| Table | Rows | Columns |
|---|---|---|
| `RenderTable` (24 columns) | One per brush: where it is, what kind it is and how it looks | `bounds`, `rot`, `hidden`, `class_bits`, `tex_name_id`, `uv_scale`, `colour`, `glow_colour`, `geometry_id`, `water_*`, `glass_*`, `fog_*` |
| `EntityTable` (55 columns) | One per thing: lights, portals, sprites, models and effects share it | `pos`, `class_bits`, `light_color`, `light_params`, `light_shadow`, `portal_*`, `effect_type`, `effect_params`, `effect_phase`, model rows |
| `MoverTable` | Movers and doors: travel, path following and the box each publishes for collision | A table with no moving rows plans and publishes nothing |
| `MonsterTable` (22 columns) | All monsters chase, see and find the ground in one batch per tick | `pos`, `team`, `awake`, `in_sight`, `target`, `target_pos`, `dist_sq`, `ground_y`, `shoot_timer`, `mode` |

## What each pass sends to GL

| Pass | How it is submitted | Route |
|---|---|---|
| Box brushes, textured | Instanced, one draw per run of rows sharing a texture | table |
| Box brushes, lit | Instanced, colour and alpha as instance data | table |
| Angled brushes, textured | One draw per texture and page from the geometry store | table |
| Angled brushes, lit | One multi-draw per stretch of rows sharing a page and alpha, in row order; colour stored per slot (`lit_geo_batched`) | table |
| Glow brushes | Boxes instanced and angled ones batched, in row order; neon stretches drawn unlit | table |
| Models | Instanced, one draw per mesh | table |
| Sprites and billboards | Instanced runs, a kept vertex array per run start; drawn after water (neither writes depth, so the later one covers the other) and before glass and fog | table |
| Decals, explosions, fire, particles | Instanced | table |
| Terrain | Its own chunk tables | table |
| Sun shadow | Boxes instanced; angled casters one draw per page; models instanced per mesh | table |
| Point-light shadows | The same three routes for each cube face; a map is redrawn only when its casters change | table |
| Lights | One uniform buffer, sent when its rows change | table |
| Fog volumes | One volume at a time: back faces, then front faces | per row |
| Glass | One brush at a time, the scene captured between them | per row |
| Water | One brush at a time, each with its own sky probe | per row |
| Player glasses | A handful of sprites | small N |

When a row cannot take the table route (two brushes sharing one angled mesh,
or a driver that rejects a batched program), the pass falls back to the
one-at-a-time draw and the picture is the same. The switches that force the
one-at-a-time paths, for comparison, are `batch_lit_geometry`,
`batch_geo_casters` and `instance_model_casters` on the renderer.

The batched lit, glow and shadow-caster routes above are HD_High's. Classic
keeps its per-mesh draws for those; its frames are locked
(`tests/visual/test_classic_lock.py`).

## Where Python still walks rows, and why

- **Fog volumes, glass, water.** Each is blended over what was drawn before
  it, and glass and water read the scene or a probe between brushes. One call
  for all of them would change the order and the picture.
- **Monster events.** Sight gained or lost, shots and search call game code
  with side effects, in row order. Chasing, sight tests and ground queries are
  batched; only the events are stepped.
- **Player collision gather.** About 23 nearby brushes per step, read as
  dictionaries. Any script can write `hidden`, `disabled` or `is_water` on a
  brush, so a column could go stale.
- **First sight of a mesh.** Turning a model recipe or an angled brush's
  planes into a loaded mesh happens once, when it first appears, not per
  frame.
- **Orchestration.** Pass order, program and texture binds per run, cache
  checks, and the fallbacks above.
- **The editor.** Qt widgets, undo, loading and saving. The 2D view keeps its
  own cull index and style cache and patches them instead of rebuilding.

Small-N crossovers (where a plain loop beats NumPy below a measured row
count) are registered in `tests/performance/test_small_n_invariant.py`.

## How it is checked

`tools/verify_identical.py` draws a set of maps and compares every pixel and
every Debug Tables array:

```bash
LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a python tools/verify_identical.py --base <older checkout>
```

```bash
LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a python tools/verify_identical.py --one-at-a-time --renderers HD_High --display-mode "Solid Lit"
```

- Against the checkout before this work: identical for Classic, HD_High and
  HD_High with the procedural sky (30 shots, 1,728,000 pixels and 3,828 table
  arrays each), with one intended exception. Sprites are now drawn after
  water, so `MonsterTest/play02` (a sprite over water) differs in both
  renderers; the other 29 shots and every table array are unchanged.
- `--one-at-a-time` compares the checkout with itself drawing one object a
  draw: identical in Textured, Solid Lit and Wireframe on four maps with
  angled brushes.
- Sun shadow map and point-light shadow array: the same texel for texel with
  batched and instanced casters as with one draw each.

These runs use a software rasteriser, so they prove the pictures match; they
are not frame-time figures for a GPU.
