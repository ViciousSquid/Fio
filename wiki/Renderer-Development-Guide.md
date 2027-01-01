> This page describes Fio 3.6 (Python). For 4.0 (Rust), read **In Fio 4.0** first.

## In Fio 4.0

There is one renderer, built in, and no renderer plugins. 3.6's Classic and HD_High are its simple and full lighting, chosen by the level of [quality](https://github.com/ViciousSquid/Fio/wiki/Renderer). A new pass is added to it.

- A pass is a file in `app/fio-app/src/passes/`, with its shader (WGSL) beside its code.
- `gfx.rs` owns the graphics card's state and calls the passes in order.
- What to draw is worked out in files that do not touch the graphics card (`mirror_views.rs`, `portal_views.rs`, `fog_volume.rs`), so tests can run without one.
- `fio-app --map X --frames N --screenshot out.ppm --quality high` draws a map without anyone at the screen (`low`, `medium`, `high` or `ultra`). `--lighting simple` or `full` chooses the lighting, `--camera` places the view.

---

# Renderer Development Guide

How to change or replace Fio's renderer. Read [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview) first for what the two built-in renderers, Classic and HD_High, do; this page is about the boundary. The authoritative contract text is `plugins/API.md` (API 3.0.0) and `engine/renderer/api.py`. The renderer contract has a version of its own, `RENDERER_CONTRACT_VERSION` (`"1.0.0"`); a renderer declares `contract_version = RENDERER_CONTRACT_VERSION`, and a plugin that registers one declares `api_version = "1.9.0"`, the API version that introduced the tables-only contract.

## The boundary

`engine.renderer` is a package with a small public surface and private implementations:

| Part | Contents |
| --- | --- |
| `engine.renderer` (public) | `Renderer` (the protocol), `RendererOptions` (optional members), `RENDERER_CONTRACT_VERSION`, `contract_violations`, `RendererContractError`, `RendererInitError`, `FRAME_INPUT`, `RenderStats`, `SelectionOverlay`, `EffectBillboard`, `WATER_QUALITIES`, and the registry: `register_renderer`, `create_renderer`, `available_renderers`, `renderer_factory`, `canonical_name`, `discover_renderers`, `renderer_label`, `DEFAULT_RENDERER` (`"Forward"`). Importing it needs no OpenGL. |
| `engine.renderer.forward` | Classic, `ForwardRenderer`, registered as `Forward` (alias `Classic`). The default, and locked (below). |
| `engine.renderer.hd_high` | HD_High, `HDHighRenderer`, registered as `HD_High`: physically based lighting, sun and sky, HDR post-processing ([HD_High Renderer](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer)). |
| `engine.renderer.core` | Optional infrastructure a renderer may reuse: `RendererCore` (textures and models, table lookups, culling, editor overlays), `terrain_gl.TerrainGL`, `gl_state`, `raw_calls` and the shared effect modules. |

Each built-in renderer is a complete package of its own; neither imports or names anything of the other.

The host (`QtGameView` and the `engine/view_*.py` classes it delegates to) depends only on the public surface.

## Tables all the way to GL

A renderer is handed **published tables**, never authored objects:

- brushes: [RenderTable](https://github.com/ViciousSquid/Fio/wiki/RenderTable); entities, lights, portals, effects: [EntityTable](https://github.com/ViciousSquid/Fio/wiki/EntityTable);
- terrain: an immutable `engine.terrain_frame.TerrainFrame` (the dense `TerrainTable`, per-slot grass and block-mesh arrays, paint maps, appearance as numbers). The renderer owns every GL resource it builds from it; `TerrainGL` is the built-in implementation and is reusable as it stands;
- decals: two arrays a frame from `engine/decal_table.py`;
- overlays: `draw_face_highlight(projection, view, triangles)`, `draw_connection_lines(projection, view, segments, colours)`, `draw_collision_visualization(projection, view, vertices, runs)` take vertex arrays (the host builds them in `engine/overlay_geometry.py`).

`RenderTable.row_changes_since(serial)` tells a reader which rows were refreshed; nothing in a renderer assigns an attribute of a table. What remains by design is GPU resource building on a cache miss (a model's draw groups, a convex brush's mesh).

`FRAME_INPUT` in `engine/renderer/api.py` names every key of the per-frame configuration with its meaning; `RenderStats` is what a renderer reports back (draw calls, triangles, `terrain_visible_chunks`, `terrain_culled_chunks`, `terrain_triangles`, `terrain_drawn_slots` ...).

## Writing a renderer

1. Implement the `Renderer` protocol and declare `contract_version = RENDERER_CONTRACT_VERSION`. You do not need to inherit or understand either built-in renderer. `docs/examples/deferred_renderer/` is a complete worked example that shares nothing with them; HD_High is the larger example, a second full renderer registered beside the first.
2. Register it, in one of two ways:
   - **A package beside Classic and HD_High.** Put it in `engine/renderer/<package>/` and declare in its `__init__.py`:

     ```python
     RENDERER_NAME = "MyRenderer"                  # the name Fio lists it by
     RENDERER_FACTORY = "renderer:MyRenderer"      # module in the package : callable
     RENDERER_LABEL = "MyRenderer (what it does)"  # optional: Settings' description
     ```

     `discover_renderers` reads these declarations as text, without importing the package, so nothing of the renderer loads until it is chosen. A package whose declarations are missing or malformed, or whose name is taken, is skipped with a line in the terminal.
   - **A plugin**: `register_renderer(name, factory)` through the [Plugin API](https://github.com/ViciousSquid/Fio/wiki/Plugin-API). It returns False in a headless or player context with no viewport.
3. Select it: it is listed in **View > Renderer**, in **Settings > Display > Renderer Performance** and by `r_renderer`. `r_renderer <name>` swaps live, in the editor or in Play (user-only: map logic cannot run it). The host creates the new renderer first; if its factory cannot be imported or raises (`RendererInitError`), if what it returns breaks the contract (`RendererContractError`, naming every violation, after which its `cleanup()` is called), or if it is not `ready`, the current one keeps running. Session settings (shadows, water quality) are carried over.

A renderer that fails to paint three frames in a row is replaced: by the renderer it replaced if it never painted, otherwise by Classic, and the editor shows a toast. Classic is the floor.

Optional members (`RendererOptions`): `animate_textures(clock)`, `draw_face_hover(projection, view, triangles)`, `draw_lens_water(drops, viewport)`, `draw_clip_faces`, and four settings the editor shows or changes when present: `hd` (`bool`; enables **View > HD preview**), `lowpower_mode` (`bool`), `reflections_enabled` (`bool`; the console's `reflections`) and `decal_reflection_fade` (`float`; `decalfade`). The host reads nothing from a renderer that is not in `Renderer` or `RendererOptions`.

## Rules the tests hold (`tests/renderer/test_renderer_boundary.py`)

- The renderer imports nothing from the editor.
- The public surface needs no GL and no implementation module.
- `core` never reaches into a renderer.
- Neither built-in renderer imports, or names, anything of the other; neither imports anything of its host.
- Host, editor and plugin code import only `engine.renderer`. A renderer implementation outside the package (the standalone player's, in `player/render`) may reuse `engine.renderer.core`, but not `forward`, `hd_high` or the private modules.
- World logic and editor state do not import the renderer.
- The protocol exposes no forward-renderer internals; nothing outside the contract is read from a renderer.
- A renderer reads only the frame input `FRAME_INPUT` documents, and the host publishes only those keys.
- A renderer writes nothing on a published table.
- The renderer contract has its own version.

## Changing the built-in renderer

- **A new column**: add it to the table (`engine/render_table.py` / `engine/entity_table.py`), fill it on the logic thread, and confirm it in [Debug Tables](https://github.com/ViciousSquid/Fio/wiki/Debug-Tables), which reads the same published snapshot and is the oracle for any column.
- **Classic is locked.** Its package (`forward/`), `core/` and `engine/shaders.py` are checked against recorded digests (`tests/visual/test_classic_lock.py`), and its frames and final fragment sources against frames stored before HD_High existed (`tests/visual/test_classic_golden.py`). After a *deliberate* change to any of those files, check the picture with `tools/hd_golden.py --check` (or `--base DIR` against another checkout), store new frames with `--update` and record the new digests with `--lock-sources`. A change meant for HD_High alone goes in `hd_high/`.
- **A new pass or shader**: Classic's shader sources live in `engine/shaders.py` (`DEFAULT_SHADERS`), HD_High's physically shaded programs in `hd_high/surface.py`. Passes shared by every display mode are in each renderer's `passes.py`; each display mode's brush drawing is in its sub-package (`textured/`, `solid_lit/`, `wireframe/`, `overlay/`). Shaders must compile under GL 3.3 core and translate to GLSL ES 3.00 for the player: a uniform shared by both stages needs the same precision in both, and a location may be 0, so never test a location for truth.
- **GL lifetime**: every GL name a renderer makes it deletes, with its context current; nothing GL is created on the logic thread.

## Guarding a change

| Check | Command |
| --- | --- |
| Renderer logic, no GL | `python -m pytest tests/renderer -q` |
| Pixels under a software rasteriser | `LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a python -m pytest -m gl -q` |
| Every shader through the Khronos compiler | `FIO_REQUIRE_GLSLANG=1 python -m pytest tests/renderer/test_shader_portability.py -q` |
| The player's GLES translation | the staged `player/tests` and `player.tools.smoke_gles` ([Testing and CI](https://github.com/ViciousSquid/Fio/wiki/Testing-and-CI)) |
| Classic unchanged | `xvfb-run -a python tools/hd_golden.py --check`; `tests/visual/test_classic_golden.py`, `test_classic_lock.py` |
| Same frames from the same tables, against another checkout | `xvfb-run -a python tools/verify_identical.py --base OTHER_CHECKOUT [--renderers Classic,HD_High] [--maps ...] [--hd-sky procedural]` |
| Frames of one renderer, picture by picture | `tools/frames_dump.py --tree PATH --out FRAMES.npz [--renderer HD_High]`, then `--compare BEFORE.npz AFTER.npz` |
| What a Play session computes | `tools/trace_play.py --json OUT`, then `--compare BEFORE.json AFTER.json` |
| Before/after equality of Debug Tables | `tools/oracle_capture.py` and `tools/oracle_diff.py` |
| Cost | `tools/bench_hd.py` (HD_High beside Classic), `tools/bench_*.py`, `tests/performance/test_renderer_benchmark.py --run-benchmarks` |

Design notes: `docs/renderers.md` (both renderers, the lock, adding a renderer) and `engine/renderer/README.md` (the package layout).
