# Fio 3.6.0 release audit: performance and hardening

Base: `f881300`. Branch: `claude/epic-cerf-gpemxb`.

Three areas were read in full, each traced from its entry point:

* **Untrusted input:** maps, `.fiopak` packages, models, images, sounds and plugins.
* **Robustness:** saving, settings, start-up, threads and exception handling.
* **Play-mode frame path:** the logic tick, the monster thread and `paintGL`.

The 3.5.1 audit (`docs/RELEASE_AUDIT_3.5.1.md`) had already closed most of the obvious holes. This pass found what was left.

---

## 1. Hardening: untrusted data

| # | Severity | Defect | Fix |
|---|---|---|---|
| U1 | High | Terrain paint restored any number of chunks. Each entry inflates to a full 256 KiB chunk, and a chunk of zeros compresses to about 370 bytes of base64. A 1.6 MB map reached 1 GiB RSS; a 64 MiB packaged map would ask for about 40 GiB. | At most `Terrain.MAX_PAINT_CHUNKS` (4096) chunks per layer. Coordinates must be valid chunk indices. |
| U2 | Medium | glTF: N `buffers` naming one external `.bin` read it N times (a package entry is inflated each time). 40 references to a 32 MiB file reached 1.28 GiB. | Each file is read once per load. Distinct external buffer bytes are capped at `MAX_GLB_FILE_BYTES`. |
| U3 | Medium | OBJ: `MAX_OBJ_TRIANGLES` bounds faces only. A file of nothing but `v 0 0 0` lines reached about 1 GiB per 30 MiB of text. | `MAX_OBJ_VERTEX_RECORDS` (6M `v`/`vt`/`vn` in total). Lines are iterated instead of building a `splitlines()` list. |
| U4 | Medium | Map-chosen sprites and HUD images were decoded by Qt with no size limit. A 140 KB PNG decoded to 137 MiB. | `asset_qt.load_image`/`load_pixmap` read the header size first and apply `check_texture_size`. |
| U5 | Medium | Player: a corrupt or undecodable package sound raised out of the frame and ended the game. | The sound is skipped and logged once, as the desktop already does. |
| U6 | Low | Export: a downloaded map's `target_map: "logs/x"` packed any project `.json` into the user's next export. | Linked maps are collected from `maps/` only, matching how the runtime resolves them. |

Checked and found sound: a `.fiopak` never runs bundled code (`plugins/` entries are refused, packages are not extracted). Other checks: per-entry and total size caps; member-name confinement; `allow_pickle=False`; bounded inflates for sculpt and paint; GIF frame budgets. There are no `pickle`, `eval`, `shell=True` or `extractall` calls in shipped code.

## 2. Robustness

| # | Severity | Defect | Fix |
|---|---|---|---|
| R1 | High (Windows) | `user_paths._can_write` used `os.access`. On Windows that only reads the read-only attribute, which folders ignore. A Program Files install, or a folder under Controlled Folder Access, counted as writable, so every settings save, autosave and crash-log write failed. | On Windows a folder is probed by creating and removing a temporary file. |
| R2 | Medium | `save_config` raised `OSError` into about 20 unguarded callers (toggles, sliders, layout). After a successful map save, the recent-files update turned "Saved" into "Error saving". | The failure is reported once per session, with a toast and the console. `save_config` returns whether it wrote. Apply & Restart stops if settings could not be saved. |
| R3 | Medium | The crash log was installed after the PyQt5, NumPy and OpenGL imports, so a broken install exited silently in windowed builds. | It is installed first. A `None` `sys.stdout`/`sys.stderr` (pythonw, Nuitka windowed) is replaced with `devnull`. |
| R4 | Medium | Closing the editor during a package export killed the daemon worker. It left a package-sized temp file and the map snapshot behind. | `closeEvent` waits for the export (up to 120 s). |
| R5 | Medium | An export that succeeded with warnings ("Missing asset", "Start map not found") showed "Export successful!". | The dialog and toast say "Exported with N warning(s)" and list them. |

## 3. Performance (Play mode)

| Change | Effect |
|---|---|
| Parented lights and portals are written only when their mover moved, or when the entity was moved by something else. | Every tick's write journalled a change and bumped `draw_version`. That discarded the visible-entity, shadow-candidate and probe caches on every frame of any map using them, even with the mover still. |
| An exploding barrel no longer rebuilds the world. Its fire, fireball and debris are indexed (`LogicWorld.add_things`/`remove_things`), given collision (`LogicCollision.sync_things`, `Soma.add_bodies`), filed by Big World and reconciled into the entity table (`EntityTable._reconcile_tail`) one by one. Plugins get a new `things_changed` event; `world_rebuilt` is now the full rebuild's alone. | Each came and went through full rebuilds: every thing and brush re-indexed (once per debris piece), every model's collision proxy and mesh bounds rebuilt, every entity-table row re-matched. With 3,000 props, explosion plus one tick went from 584 ms to about 67 ms (the rest is the blast's own physics contacts), and debris expiry from 180 ms to 6 ms. `tests/performance/test_explosion_bounded_work.py` counts the work. |
| Bullet marks are capped at 128 and drawn in one call from a buffer uploaded only when a mark is made or expires. Three per-frame copies in `paintGL` that nothing read are removed. | Marks lived 20 s with no cap, each republished as a dict every frame and drawn with its own model matrix and draw call. Their alpha uniform was never set, so marks could be invisible when no other overlay had run. |
| `ShaderLoader` writes a default shader only when the file is missing or differs, atomically. | About fifty `assets/shaders/*.glsl` files were rewritten on every launch, non-atomically. |
| `MonsterAIThread` sleeps until the next tick is due, as `LogicThread` does. | `0.9 × (tick − elapsed)` woke early. Updates landed in alternating short and long gaps, and monsters juddered. |
| `gl_state.active_texture` / `depth_mask` / `blend_func` answer from the frame's tracked state. | The effect, particle, heat-haze, decal and lens passes no longer make six `glGet*` calls each per frame. On threaded drivers each one can stall. |
| The split-screen HUD uses the cached font and `QStaticText`. | No `QFont`, `QFontMetrics` or text reshaping per frame. |

## 4. Saving and user data

These were listed as decisions and follow-ups in the first pass; all are now fixed.

| # | Defect | Fix |
|---|---|---|
| S1 | A built Fio kept settings.ini, autosaves, saves and logs in its install folder whenever it was writable, and its Save and Open dialogs started in the install's `maps/`. Replacing the bundle or unzipping a new build over the old one deleted them, and writing inside a signed Fio.app broke its signature. | A frozen build always uses `user_data_dir()`. The first time, it copies an earlier build's settings.ini, `saves/*.fiosave` and `maps/*_autosave.json` from the install folder. Save As starts in `Documents/Fio/maps`; saving a shipped map makes a copy there. Exported packages go to the user folder too. A source checkout is unchanged. |
| S2 | Map logic's `save`/`quicksave` (carried over from 3.5.1) overwrote the user's save slots. | When issued by map logic, `save`/`quicksave`/`load`/`quickload` use the map's own slots, `map-<map>-<name>.fiosave`, with at most 16 per map. |
| S3 | Autosaves were named `<basename>_autosave.json`, so two maps with the same name, and every untitled map in every editor, shared one. | `<basename>-<path hash>_autosave.json`; an untitled level uses this editor's start time and process ID. The `_autosave.json` suffix is unchanged, so cleanup and the shipped-map filters still apply. |
| S4 | An explicit save left nothing to go back to. The map was written before its `.paint` file, so a failed paint write or a stop in between left a map naming paint that was missing or stale. | `<map>.json.bak` and `<map>.paint.bak` hold the files the save replaced (not for autosaves, and not when the map is unchanged). The paint file is written first. |
| S5 | A Logic Graph Apply whose undo checkpoint failed swallowed the error, applied anyway, and Ctrl+Z then skipped it. | The user is asked; No (the default) leaves the scene untouched. |

## 5. Verification

* `tests/regression/test_release_hardening_3_6.py` covers U1–U3, U5, U6, R1 and the parenting change. `tests/persistence/test_atomic_saves.py` now expects R2's return value instead of an exception.
* Core + Qt tiers (offscreen): 12,183 passed. Three failures, all triaged:
  * The vocabulary boundary test caught "GiB" in a terrain comment; fixed in `a1d41ea`.
  * `test_model_sends` caught `gl_state.blend_func` resolving GL constants at import; fixed.
  * `test_restore_world_on_stop` read source while it was being edited; it passes.
* GL tier (llvmpipe under Xvfb): 636 passed, 1 failed. The failure is `test_classic_golden`: four frame differences (DevTest/play02, MonsterTest editor/play02/play24). The base commit gives the same pixel counts on this machine, so they come from the local software rasteriser.
* Second pass (explosions, saving, bullet marks, shader cache): new tests in `tests/performance/test_explosion_bounded_work.py`, `tests/e2e/test_bullet_marks.py`, `tests/editor/test_map_writes.py`, `tests/editor/test_user_paths.py`, `tests/editor/test_logic_graph_history.py`, `tests/e2e/test_save_restore_in_play.py` and `plugins/bigworld/tests/test_bigworld_cell_membership.py`. Core + Qt tiers: 12,227 passed, none failed. GL tier: 637 passed; the only failure is the same `test_classic_golden` set, pixel for pixel.
* `tools/hd_golden.py --base <f881300 checkout>`: **identical** after both passes. The Classic renderer draws the same frames, pixel for pixel, before and after. The Classic source lock is re-recorded.
* Test environment: the container needed CI's Qt/XCB/EGL packages installed first. Without `libegl1` every test importing OpenGL errors at collection.
