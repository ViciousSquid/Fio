# Fio 3.6.0 systems audit: physics, terrain, curves and GUI surfaces

Base: `4a0bf494`. Branch: `claude/relaxed-albattani-jo834r`.

This pass read the systems that are new in 3.6 from their entry points: Soma physics, multi-terrain, Bezier curves and patches, and GUI surfaces. Portals and Monster AI were checked where they meet them. Each system was checked for three things:

* **Performance:** work done when nothing has changed, and Python loops where the tables already hold the answer.
* **Persistence:** what survives save, load, undo and the player.
* **Renderers:** what the systems hand to the Classic and HD renderers, and when.

The rules for changes:

* A change must produce exactly the same output as the code it replaces. Each was checked A/B against the old code on the same inputs.
* A change must be measurably faster.
* Small-N Python paths that were already measured are left alone.
* Where an optimisation could not be made exactly equivalent, it is listed as a finding and not applied.

---

## 1. Changes made

| # | Area | Problem | Change | Measured |
|---|---|---|---|---|
| C1 | GUI | Every painted frame scanned every brush ref in Python to find GUI screens. Maps with no GUI paid it too. | The render table gives brushes with a GUI layout a class bit (`CLASS_GUI`). The table computes `gui_slots` only when it re-reads rows, and `_gui_brushes` reads those slots. `set_layout` journals the brush when a layout is added or removed, so the table re-reads it. | No-GUI frame: 15 / 153 / 1,333 µs at 500 / 5k / 40k brushes, down to 0.12 µs. The output matched the old scan on 32 frames of edits. |
| C2 | GUI | `LogicGui.tick` built the store lookup every tick, even with nothing focused. `store_lookup` built a dict of every authored value on each call. Bindings and conditions were parsed again on every call. | The lookup is built only on the focused branch. The authored dict is built on the first registry miss. Binding and condition parsing use an LRU cache keyed on the text. | 80–100 µs per tick saved with 3,000 things. `bound_values` went from 26.6 to about 11 µs. A 200k-case fuzz against the old parsers matched exactly. |
| C3 | Physics | `world_contacts` called `curve_contacts` for every cell, even cells with no curve brushes. | `_CellRows.any_curves` is set once when the cell is built, and curve contacts are skipped when it is false. | No-curve maps: 260 → 85, 747 → 252, 1,077 → 497 and 6,972 → 2,448 µs (1 / 8 / 50 / 300 bodies). The contacts matched exactly. |
| C4 | Curves | Each frame that touched a curve brush's transform ran `find_seams` over every curve, even if no seam input had changed. | The table remembers each curve slot's seam input: brush identity, position and patch data, with control points kept as float64 bytes. It rebuilds seams only when that input changes. The memo is cleared on `adopt` and on every path that already cleared seams. | An idle frame touching 5×5 curves took 13–17 ms and now takes about 0.1 ms. Over 22 edit steps, including `adopt`, the seams, surfaces and rebuild sets matched exactly. |
| C5 | Player | The player loaded curves and brush kinds without the sanitising the desktop does. A malformed patch from a package reached the mesher as it was. | `player/world.py` runs `patch_geometry.sanitise` and `brush_kinds.sanitise` after texture migration and logs the same warnings. | Correctness only. |
| C6 | Saving | Loading a save in Play mode set entity positions but left Soma bodies where they were. Props jumped back to their pre-load places on the next step. | `Soma.restore_placements(entities)` moves the bodies to the loaded positions, zeroes their velocity and spin, and wakes their dependents and any floating bodies nearby. `savegame._overlay_entities` calls it for every entity whose position it set. | `tests/e2e/test_save_restore_bodies.py` fails before the change and passes after it. |
| C7 | Terrain undo | A checkpoint stored the active terrain's CSG, paint and stamps but not which terrain they belonged to. With a different terrain selected, undo wrote the first terrain's fields over the selected one: one lost its edits and the other gained them. | Checkpoints store `terrain_id`. Undo writes the fields back into that terrain's record, and `_resync_terrain_after_history` resyncs that terrain. | `test_undo_restores_the_terrain_it_was_taken_of_not_the_one_selected` fails before the change and passes after it. |
| C8 | Terrain | Switching off the selected terrain hid every terrain on the map, in the editor and in desktop Play. `_publish_terrain` returned early, before it published the others. | The selected terrain, when off, publishes `None` as the first frame. The others publish as before. Both renderers already skip a `None` first frame. With the selected terrain on, the output is unchanged. | `tests/engine/test_publish_terrains.py` fails before the change and passes after it. |

## 2. Findings not changed

None of these was changed, for one of three reasons:

* no exactly equivalent version exists;
* the fix would change behaviour or the save format;
* the file is under the Classic source lock (`engine/renderer/forward`, `engine/renderer/core`, `engine/shaders.py`).

They are listed by expected impact.

### Physics (Soma)

| # | Finding | Cost measured | Note |
|---|---|---|---|
| P1 | An explosion calls `impulse()` once per body. | 8.8 ms at 300 bodies; a batched version takes 107 µs. | The batched version adds floating-point terms in a different order. It needs its own A/B proof before it can replace the loop. |
| P2 | `_standing_meshes` loops over mesh bodies in Python every step. `prop_physics` forces `simple`/mesh shapes, although the README says the default is `aabb`. | 1–2 ms per step at 300 mesh bodies. | Settle the default first. Then the standing test can use the contact table. |
| P3 | `runtime_entries` proxies are never pruned, and `_publish` walks every row. | Grows over a long session that spawns and removes things. | |
| P4 | `render_poses` uses numpy at every N. | Python is faster below about 12 bodies. | A small-N branch is possible. It was left alone because the gain is a few µs per frame. |
| P5 | Brush bodies are not interpolated between steps. Body velocity and sleep state are not saved. | — | Behaviour. C6 puts bodies back in place but starts them at rest. |
| P6 | `sync_bodies` calls `add_body` once per body. `_sync` runs an identity loop. | Shows on world rebuilds only. | |

### Terrain

| # | Finding | Cost measured | Note |
|---|---|---|---|
| T1 | `weld_dirty_region` samples the neighbours' own height ranges again on every dab. | About 10 ms per dab. | Tried and **rejected**. The cached version was not exactly equivalent: the old code re-reads each neighbour's own earlier sculpts. A cache needs a version key covering every input to the sample. |
| T3 | Changing the active terrain frees its GL resources and uploads them again. | — | In `forward/passes.py`, which is under the Classic source lock. |
| T4 | The frame's terrain publish/advance bookkeeping grows with the number of terrains. | Big World fill takes 16 ms at 21 terrains. Steady advance takes 0.56 ms with one terrain. | |
| T5 | `resize_chunks` calls `cleanup()`, which drops the whole terrain: refilling it takes 45 frames. Shrinking the heightmap stretches the heights. | — | The stretch is a behaviour bug. |
| T6 | Sculpt brushes use per-cell Python loops. | 8–20 ms per dab. | Vectorising them changes rounding. |
| T7 | Fill blends with only the first 7 neighbours. | — | Behaviour. |
| T8 | `terrain_gl` makes `glGet*` queries every frame. | — | Under the Classic source lock. |
| T9 | The player compiles the terrain programs once per terrain. Toggling flat mode rebuilds the heights. | Load time. | |

### Curves and patches

| # | Finding | Note |
|---|---|---|
| B1 | A drag frame runs `find_seams` twice: once for the table and once for the editor preview. | C4 removes the idle cost. The drag frame still pays twice. |
| B2 | The normals cache is cleared whenever it reaches 1,024 entries. | An LRU would keep the hot patches. |
| B3 | `find_seams` reads the point lists again on every call. | C4 skips the call when nothing changed. |
| B4 | A curve grouped with a mover collides at its authored position. | Behaviour bug. |
| B5 | The 2D views evaluate the wire grid again on every repaint. | |
| B6 | Building collision for many curves is slow. Most of the time is garbage-collector pauses. | Pausing `gc` around the build would help. |
| B7 | There is no vertex budget per patch or per map. | Hardening. |
| B8 | A degenerate patch gets zero normals. Hidden curves still take part in seams. A malformed curve is kept as a solid box. | Behaviour. |

### GUI surfaces and portals

* `face_frame` costs about 65 µs per face per frame. It cannot be cached on placement stamps, because parked movers move without stamping.
* Portals: no findings.

## 3. Pre-existing test failures

These fail at base `4a0bf494` as well:

* `tests/renderer/test_renderer_boundary.py::test_outside_code_imports_only_the_public_package`: `editor/console_commands.py` imports `engine.renderer.registry.ALIASES`.
* `tests/renderer/test_renderer_boundary.py::test_nothing_outside_the_contract_is_read_from_a_renderer`: `engine/qt_game_view.py` reads `draw`.
* Staged player: `player/tests/test_scene.py::TestTerrainPrograms` (two tests) expects `main` but finds `fioWeldMain`.

Section 4 records how each was resolved.

## 4. Verification

The three pre-existing failures in section 3 are fixed: the renderer boundary
by C-series changes to `console_commands.py` and `qt_game_view.py`, and the
staged player terrain programs by the test applying the weld source.

`tests/renderer/test_terrain_defaults.py` asserted that a new terrain's biome
*is* the shared `BIOMES` preset. That sharing was the bug behind the
order-dependent multi-terrain failure (one terrain's biome edit changed the
preset every later terrain started from), so the test now asserts an equal,
separate copy.

Results, all at the commit that adds this section, Linux, Python 3.13:

| Tier | Command | Result |
|---|---|---|
| Core + Qt (offscreen) | `python -m pytest -m "not gl and not benchmark" -n 4` | 14165 passed, 111 skipped |
| GL (llvmpipe, Xvfb) | `LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a python -m pytest -m gl -n 4` | 696 passed, 11 skipped |
| Staged player | `python -m player.tools.stage_runtime <dir>`, then `python -m pytest player/tests -n 4` inside it | 218 passed |

`tests/e2e/test_renderer_hot_swap.py::test_swapping_during_play` compares
pictures across a wall-clock gap. It failed once while the GL and core tiers
ran at the same time (8 workers on the machine), and passed 7 of 7 runs alone
or beside the core tier, and in the GL tier run above. Treat a failure of it
under heavy parallel load as load, not a regression.
