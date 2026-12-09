# Fio 3.6.0 performance audit: HD_High renderer

Scope: the per-frame CPU and GPU work of `engine/renderer/hd_high/` and of the
shared code it calls each frame. Rules for any change:

- it must give bit-identical output;
- it must be measured faster;
- it must not be a micro-optimisation;
- it must not touch the locked Classic sources (`engine/renderer/forward`,
  `engine/renderer/core`, `engine/shaders.py`).

## How it was measured

- **Machine.** Software GL (llvmpipe) under Xvfb. Where only CPU submission
  cost was wanted, Mesa's no-op driver (`GALLIUM_NOOP=1`) was used. There is
  no GPU in the audit container, so GPU-side figures below are estimates
  unless marked as measured.
- **Deterministic frames.** HD frames depend on wall-clock time (sky drift,
  water and flame animation). For A/B comparisons the clock was replaced with
  a stepped one, so two builds render the same frame sequence. Pictures and
  shadow depth maps were then compared by hash.
- **Baseline.** CPU time per steady frame on stock maps is about 2.6–3.3 ms.
  `tools/bench_hd.py` pass breakdown on llvmpipe at 960×540 (Office_Corridor):
  scene 16 ms, AO 6.2, reflections 6.9, bloom 4.5, compose 10.5. Those passes
  are rasterisation and are only proportionate on real hardware.
- **GL calls per steady frame.** 258 on Office_Corridor and 232 on
  Light_Test. Of these:
  - six are state queries: viewport, draw FBO and scissor in `_postfx_begin`;
    clear colour in `_env_begin`; two `glIsEnabled` calls through `gl_state`;
  - two are occlusion-query polls, which never wait.

## Changes made

| # | Change | Commit | Measured |
|---|---|---|---|
| P1 | Sun and point-light shadow redraws keep each light's resolved model casters (the recipe → model lookup, the instancing check and the per-mesh grouping) while the rows in reach, their recipes and what each recipe loads to are unchanged. The memo is checked by bytes plus one lookup per distinct recipe, so it hits across the double-buffered tables. | b5037fe7 | Resolve plus group, per light per redraw: 50 models 31 → 6 µs; 200 models 111 → 6 µs; 800 models 452 → 7 µs. Below 4 models the difference is within 0.6 µs. Sun map draw at 800 props: 1.13 → 0.55 ms. |
| P2 | `water_joins.frame_joins` / `water_bodies` (used by both renderers and the caustics) keep their last answer, keyed on the water rows' own numbers. A kept answer is exactly what recomputing gives. When water flows, the seam flow is still worked out from the time every frame. | dc93cf2e | Static water (old → new): 2 rows 131 → 24 µs; 32 rows 860 → 24 µs; 128 rows 2.0 ms → 19 µs; 512 rows 19.8 ms → 49 µs. Flowing: 495 → 64 µs at 32 rows; 22.8 → 1.3 ms at 512 rows. Water moving every frame misses every time and costs 7–30 µs more (2–9 %). |
| P3 | Angled-brush face runs are kept between frames, in both renderers. The geometry arena, its handles and the shared store carry a serial that moves when a run is placed, released or compacted, and the face layout is keyed on it (core relocked). | aebd6d78, 668f2de3 | 3,000 angled brushes: Classic 3.1–3.9 → 0.9–1.4 ms, HD 3.8–4.1 → 1.5–1.7 ms. |
| P4 | The sun's moving layer copies and redraws only the texels a changed mover covers, where it was and where it is, under a scissor. A point light's cube map redraws only the faces a changed caster reaches. An Environment change keeps the static sun layer unless its light matrix changed. Fixed alongside: making the sun layers' framebuffers left the static one bound. | d98d7e33 | llvmpipe, sun pass: 4.2 → 1.3 ms (1 prop), 7.2 → 2.0 ms (40), 16.5 → 4.5 ms (200); frame 36 → 27 ms. Cube maps 8.5 → 5.0 ms and 12.4 → 6.6 ms (2–3 faces drawn of 6). |
| P5 | The shaded opaque pass reuses the prepass's instance streams; HQ water reuses the decal pass's depth copy while nothing has written depth; each kept sprite batch has its own buffer; the frame colour's mip chain stops at level 6. | 05a68d61 | Brush streams 1.20 → 0.73 ms (500 brushes), 3.48 → 2.03 ms (3,000). Sprite pass at 2,000 sprites 1.55 → 0.67–0.80 ms (30 → 0 re-uploads over 30 frames). Water: one depth copy fewer per frame (GPU, not measured here). |
| P6 | GL state the frame knows is not asked: cull face, front face and current program from `gl_state` (both renderers, terrain skirts, clip faces); the HDR target's framebuffer and viewport for the shadow passes' restores and the colour copies (`_postfx_bound`); the clear colour from the view (`clear_colour`). | 428d22a7 | A glGet costs 7.4–8.6 µs here before any driver sync. 3 HD frames with sun and point shadows, glass and decals: viewport 10 → 4, framebuffer 13 → 5, read framebuffer 7 → 2, read buffer 3 → 0, clear colour 3 → 0. |
| P7 | `native_surface` is on by default for every renderer. | a581381d | Saves Qt's full-screen copy per frame. |

How P1 to P6 were shown identical:

- **P1.** 24 stepped frames of a scene with a mover, static props (one moved
  now and then) and a shadow-casting lamp. The pictures, sun depth maps and
  caster counts match the previous build.
- **P2.** 640 calls compared against the previous functions by the bytes of
  every float. The calls alternate two buffers and include:
  - moved, hidden and re-flagged rows;
  - changes to wave, spread and flow settings;
  - zero, negative, NaN and large times;
  - layouts where nothing joins.
- **P3–P6.** `tools/verify_identical.py` against the build before them
  (HD_High with the default and the procedural sky, and Forward; the render
  oracle on): identical, 30 shots each. The Classic goldens and
  `tools/hd_golden.py --base` are identical. Tests pin each one against a
  whole redraw or a fresh copy (`test_hd_sun_layers.py`,
  `test_hd_water_depth_reuse.py`, `test_hd_known_state.py`). The kept GL
  state answers are checked against GL by the oracle
  (`FIO_RENDER_ORACLE`).

## Found, not changed

Items 1–7 and 10 below were done after the audit (P3–P6). Item 8 and part of
the state queries were left, for the reasons given with them.

Ranked by expected gain. "Est." means read from code, not measured.

### Worth doing, inside `hd_high`

1. **Angled-brush face runs are rebuilt every frame.**
   - Where: `textured/brushes.py:266-345`, and the lit path in
     `solid_lit/brushes.py:119-240`. The work repeats under the prepass and for
     each portal view.
   - Cost, measured with the profiler on, no-op driver: about 3 ms per frame
     at 3,000 angled brushes. Box brushes are already memoised
     (`_face_derived`); angled ones are not.
   - Fix: a layout memo keyed like `_pass_memo`, plus a counter for geo-run
     compaction. `_compact_geo_runs` moves `run_base` without bumping
     `geometry_version`.
   - Why not done: the clean place for that counter is the geo store in
     `core/`, which is locked. Classic has the same gap. **Decision for the
     owner:** relock core with a compaction counter (it would serve both
     renderers), or keep an HD-only override.
2. **The sun's moving layer redraws everything in reach.**
   - Where: `environment.py` `_env_draw_shadow_map`. Every frame in which
     any caster moves, it blits the 4096² static map and redraws every movable
     caster in reach. In a map that fits one shadow map, that is every model.
   - Fix: draw models that cannot move into the static layer, and/or redraw
     inside a scissor around the changed rows' old and new light-space
     bounds. Depth is a minimum, so order does not matter.
   - Est. 0.3–1 ms GPU per frame in play. Needs a GPU to measure, and a
     pixel A/B on the scissor rounding.
3. **Point-light cube maps redraw all 6 faces for any change in reach.**
   - Where: `lighting.py`.
   - Fix: redraw only the faces whose frustum the changed rows' old or new
     spheres touch.
   - Also, candidates come from `d² ≤ 4·reach²`. A model between reach and
     twice reach forces a redraw although the far plane clips it.
   - Est. 0.2–0.5 ms GPU per light per redraw.
4. **The static sun map is discarded on any Environment change**
   (`environment.py:759-764`).
   - Dragging bloom, exposure or tint sliders in the editor redraws the
     4096² static map on every frame of the drag.
   - The map depends only on the light matrix, its size and the casters.
   - Fix: drop the reset and key the signature on the exact matrix bytes.
     Editor-only.
5. **The prepass and the shaded pass upload the same instance data twice.**
   - Where: `renderer.py:1417-1456`. The two passes use different
     `_stream_key`s.
   - Fix: share the stream. This halves VRAM for it and avoids a double
     upload of moved rows.
6. **High-quality water copies scene depth again** (`passes.py:1995`), when
   decals, explosions or particles already made the identical copy this
   frame.
   - Fix: a validity serial, reset when anything writes depth.
   - Est. 0.1–0.4 ms GPU at 1440p–4K.
7. **The sprite instance buffer is shared.**
   - Flames, billboards, glasses and portal sprites all use one buffer, so
     the kept sprite batch is uploaded again every frame in Play.
   - Fix: one buffer per kept batch.
   - Est. 50–200 µs at a few thousand sprites.
8. **The Overlay and Wireframe display modes issue one draw per brush.**
   - Where: `overlay/triangles.py:49`, `wireframe/edges.py:49`.
   - Instanced drawing is identical in principle: white lines with no blend,
     or a minimum depth. It needs `invariant gl_Position` and a pixel diff
     to prove.
   - Est. 25–50 ms at 5k brushes, in those modes only.
   - **Not done:** the model matrix would come from an instance attribute
     instead of a uniform, in a new vertex shader. `invariant` only binds
     the same expression in both programs, and the existing `simple`
     shader is shared and locked, so the lines' rasterisation cannot be
     shown identical. Editor display modes only.
9. **The scene's data attachment (RGBA16F) stays a draw buffer after its
   last reader, the resolve.**
   - Fix: switch to one draw buffer after the resolve, and for the whole
     frame when reflections are off.
   - The gain depends on the driver, so measure on target hardware.
   - **Not done:** not provably identical. Programs that write no second
     output leave that attachment undefined, and a frame that clears only
     depth keeps stale data there. The gain depends on the driver.
10. **`glGenerateMipmap` builds the full chain, but at most level 6 is
    read.**
    - Fix: set `GL_TEXTURE_MAX_LEVEL` to 6. That saves 4–6 tiny dependent
      passes at 1080p–4K.
    - Identical by the GL specification. Needs a GPU to show a gain.

### Small or conditional

- **State queries.**
  - Every frame: viewport, draw FBO, scissor and clear colour
    (`postfx.py:617-622`, `environment.py:786`).
  - On redraw frames: sun and point-light restore state
    (`environment.py:1207`, `lighting.py:914-929`).
  - Per colour capture: 3 calls in `_read_buffer_is_float`
    (`passes.py:2311`, `portals.py:434`).
  - With decals: `decals.py:651`.

  On a single-threaded driver each costs a few µs. On a threaded driver
  (NVIDIA threaded optimisation, Mesa glthread, and possibly Adreno on
  Windows) each may force a sync.

  **Done (P6):** the clear colour (the view passes the colour it set), the
  shadow passes' framebuffer and viewport restores, `_read_buffer_is_float`
  and the cull face, front face and program reads. **Left:** the viewport,
  draw framebuffer and scissor that `_postfx_begin` asks once a frame, and
  the scissor box the shadow passes restore. Qt sets those before the
  frame, and the view cannot prove what it left without asking.
- **`openness.sky_share`** builds N×3 temporaries before its cheap prefilter.
  0.1–0.3 ms at 10–20k casters, every 4th frame while moving.
- **The reflection-probe memo keys on `draw_version`**, so it never hits in
  play. About 5–10 µs per probe.
- **`_env_lamps` and `has_light_volumes`** scan every light slot each frame.
  Tens of µs only in maps with thousands of lights.
- **`display_to_scene` ×2 and `skylight.grid_for`** run every frame,
  about 20–30 µs each.
- **Decals are re-gathered and re-uploaded every frame.** Bounded at tens
  of µs.
- **Portal views classify every entity every frame** (`core/visibility.py`,
  locked). 0.1–0.5 ms per portal at 10k entities.

### Rejected

These were rejected as not provably identical, or as undefined in GL 3.3:

- sampling the live depth texture instead of the depth copy (a feedback
  loop);
- multiplying AO in by blending (blend precision);
- skipping shafts or the frame clear;
- moving AO into compose (changes the order against blended passes).

### Already well optimised

These were checked and found already well optimised:

- uniforms, bindings and caps are diffed per frame;
- uniform locations are cached;
- the env map, sky light, probe maps, light grid and light UBO are redrawn
  or re-uploaded only on change;
- the static sun layer is kept;
- every post pass is gated on its strength;
- the resolve is skipped when it is not needed;
- bloom, AO and shafts run at reduced resolution and in compact formats;
- the overdraw query never blocks;
- shadow passes on a still frame make no GL calls.

## Native surface and Classic

`native_surface` does not change what HD_High renders. It sends the finished
frame straight to the window's back buffer, which saves Qt's full-screen copy
and about a frame of latency.

Classic draws far fewer full-screen passes, so on a tile-based Adreno GPU
that saved copy is a larger share of its frame. `native_surface` is now on
by default for every renderer (P7). `tools/bench_kiosk_presentation.py`
measures the difference on a given machine.

## Found while doing these: a missed shadow caster (not changed)

`core/visibility.py:381` and `:506` count a brush as a shadow caster of a
point light when the light's reach meets a sphere of radius
`max(half)`. A box's bounding sphere has radius `|half|`, up to √3 times
that. So a brush whose corner is within reach, but whose centre is farther
than `reach + max(half)`, casts no shadow from that light. Fixing it adds
casters and so changes frames; it is left for the owner to decide.
