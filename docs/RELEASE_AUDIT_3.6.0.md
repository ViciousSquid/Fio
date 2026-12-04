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
| Barrel debris rebuilds the entity caches once per batch, not once per piece. Removals are one filtering pass, not repeated linear `del`. | Up to 16 full rebuilds per barrel (8 pieces in, 8 out), each a pass over every thing and brush, collapse to 2. |
| Bullet marks are capped at 128. Three per-frame copies in `paintGL` that nothing read are removed. | Marks lived 20 s with no cap, each republished and drawn with its own draw call. |
| `MonsterAIThread` sleeps until the next tick is due, as `LogicThread` does. | `0.9 × (tick − elapsed)` woke early. Updates landed in alternating short and long gaps, and monsters juddered. |
| `gl_state.active_texture` / `depth_mask` / `blend_func` answer from the frame's tracked state. | The effect, particle, heat-haze, decal and lens passes no longer make six `glGet*` calls each per frame. On threaded drivers each one can stall. |
| The split-screen HUD uses the cached font and `QStaticText`. | No `QFont`, `QFontMetrics` or text reshaping per frame. |

## 4. Decisions for the maintainer (not changed)

* **User data lives in the install folder** when it is writable. That covers settings.ini, autosaves, logs, and the Save and Open dialogs' starting folder `maps/`. On macOS `Fio.app/Contents/MacOS` is writable once in /Applications. Replacing the bundle or unzipping a new build over the old one deletes that data, and writing inside a signed bundle breaks its signature. The fix is to always use `user_data_dir()` in frozen builds, seeded from the bundle, with maps in a per-user Documents folder. This changes where existing users' files are, so it needs a migration.
* **Map-issued `save`/`quicksave`** (carried over from 3.5.1). Map logic can still overwrite the user's save slots.
* **Autosave names** are `<basename>_autosave.json`. Two maps with the same name in different folders share one, and so does every untitled map. Adding a path hash changes the cleanup logic and tests.

## 5. Follow-ups (deferred)

* Draw bullet marks with one instanced call (`draw_billboards`), from an array rebuilt only when a mark is added or expires.
* Keep `<map>.json.bak` on explicit save, and write the `.paint` file before the map.
* `ShaderLoader._ensure_defaults` rewrites about 50 `assets/shaders/*.glsl` files on every launch. It should write only files that are missing or different, atomically.

## 6. Verification

* `tests/regression/test_release_hardening_3_6.py` covers U1–U3, U5, U6, R1 and the parenting change. `tests/persistence/test_atomic_saves.py` now expects R2's return value instead of an exception.
* Core + Qt tiers (offscreen): 12,183 passed. Three failures, all triaged:
  * The vocabulary boundary test caught "GiB" in a terrain comment; fixed in `a1d41ea`.
  * `test_model_sends` caught `gl_state.blend_func` resolving GL constants at import; fixed.
  * `test_restore_world_on_stop` read source while it was being edited; it passes.
* GL tier (llvmpipe under Xvfb): 636 passed, 1 failed. The failure is `test_classic_golden`: four frame differences (DevTest/play02, MonsterTest editor/play02/play24). The base commit gives the same pixel counts on this machine, so they come from the local software rasteriser.
* `tools/hd_golden.py --base <f881300 checkout>`: **identical**. The Classic renderer draws the same frames, pixel for pixel, before and after. The Classic source lock is re-recorded.
* Test environment: the container needed CI's Qt/XCB/EGL packages installed first. Without `libegl1` every test importing OpenGL errors at collection.
