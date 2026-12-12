# fio-rs status

A subsystem is **done** only when it compiles and has meaningful tests,
including parity evidence against the Python reference.

| Crate | State | Evidence |
|---|---|---|
| `fio-json` | done | 13 tests; corpus: all 38 shipped maps (20 MB) parse and re-serialise byte-identically |
| `fio-math` | foundation | 4 unit tests; grows as consumers need |
| `fio-world` | in progress (lead) | `spatial` (cell convention, `CellIndex`, `cells_within` both paths vs brute force), `journal` (change tracking with overflow), `slots` (generational handles over packed rows), `store`/`world` (authored records + hot SoA columns, id index, single write path): 17 tests; every shipped map loads into `World` and re-exports to an identical document; `load::load_map` runs the full editor pipeline (format validation/migration → geometry load steps → entity classes → canonical document) and all 38 maps are a load→save fixed point. Not yet: play overlays, render/entity table publication |
| `fio-format` | done (document layer) | 94 tests: validation (exact Python messages), `.fiopak` ZIP reader/writer (own ZIP + CRC32, `miniz_oxide` for deflate; all 14 shipped archives read with valid CRCs), `Level`, load/save key order, mass migration, id dedupe, `.fiosave` schema, atomic writer. All 38 maps validate and round-trip. Deferred: geometry migrations (hook `BrushMigrator`), savegame capture/restore, package asset discovery, bzip2/LZMA members |
| `fio-entities` | done (load/save) | 39 tests: 24 core entity classes + shipped plugin classes as a data-driven registry; Python-literal healing; corpus over 14,170 entities (no loss, save→load→save fixed point). **Differential (verified 2026-12-11):** `tests/diff_fixtures.rs` passes both tests (exact compact-JSON equality, nothing relaxed): every `things` record of every shipped map vs Python `Thing.from_dict(...).to_dict()`, and fresh `cls().to_dict()` for all 30 classes in `defaults.json` (core + plugin + `Trigger`). Regression tests in `tests/plugin_parity.rs`. Deferred: world-level post-load steps (portal groups, primary PlayerStart, item sync) |
| `fio-geometry` | done (brush core) | 184 tests: windings/convex kernel, planes, clipping, hulls, transforms, face materials (`CANONICAL_MAP_VERSION=4`), placement (`MAP_VERSION=5`), kinds, tool textures, load-time migration pipeline; all of `tests/geometry/*` ported; corpus: 68 angled + 16,473 box brushes are sound convex solids (Euler V−E+F=2). Deferred: patch tessellation/seams/presets, mover-table caches, `BulkBoxes`. Parity risk: BLAS summation order (≤ a few ulps) until fixtures run |
| `fio-logic` | done (logic core) | 174 tests: `state_values` exact port (Python int/float/str parsing quirks incl. underscores and Unicode digits), LogicState stores, `OutputConnection`, I/O registry (all 211 Python type/input pairs), `IoManager` dispatcher (delay queue, depth-64 loop guard), relays/gates/timers/light fades, trigger state machine; world-touching inputs routed through `IoHost`/`TriggerHost` traits. Python quirks ported and flagged (e.g. same-`update()` events fire in queue order, not due order). **Parity risk:** Python's simultaneous trigger enter/exit order depends on set hashing — not reproducible; Rust fixes it (player, props, monsters, by x) |
| `fio-physics` | grid + player done for the brush world; rigid bodies deferred | 86 tests. `grid::SpatialGrid`: populate / add_static / `sync` through the brush journal (flag writes refresh live bits, placement or shape edits refile), movers filed for their travel and re-derived from `MoverRuntime`, off-range, get_potential_colliders, get_nearby_brushes, overlaps_wall(_batch), raycast_down(_batch), box_pairs, columns, line of sight/sound (scalar walk, DDA traversal), ray_hit_distances, doors_near, gravity volumes, `Terrain` hook — ports of tests/spatial/* and the grid/LOS parts of tests/physics/*. `player::Player`: Quake-2 movement, AABB passes, step-up, duck + view easing, jump lockout, water/swim/waterjump, zero-g, convex capsule depenetration, final ground state, terrain, void, `_Reach` mover broad phase — ports of test_player_collision.py / test_quake2_movement.py. Scenario: every shipped map with a PlayerStart, 300 ticks of play, never inside a solid box. `rules`/`setting`/`brush_body`. Precision mirrors PyGLM per value (f32 storage, f64 component arithmetic); `tests/fixtures.rs` compares **exactly** against `diff/python/test_emit_physics_fixtures.py` (not yet generated). Deferred: model-mesh (Prop) triangle collision, Soma bodies as player colliders, portal holes, gravity frames, editor-preview movers, `rigid.py`, `soma.py` |
| `fio-sim` | in progress (Milestone 2B implementation; formatting fix pushed, full CI pending) | 14 tests including an end-to-end delayed-trigger-to-LogicState Play test. Owns `PlaySession`, `IoManager`, the `WorldIoHost` bridge, fixed-step schedule, trigger polling, LogicState stores, timers/light fades, input edges and reversible `WriteLog` restoration. Next: Milestone 2C runtime mover/door motion. Earlier run #48921432867 exposed `rustfmt` issues in `host.rs`; those six formatting corrections are in commit `706a68e`. The latest code workflow is pending. |
| `fio-ai` | in progress (agent) | MonsterTable + monster AI, MT19937 parity for `random`/`numpy.random` |
| `fio-render` (data side) | in progress | 4 tests; typed column, interning and Python compatibility helpers are compiled and tested; render-table publication and GPU backends are not implemented |
| `fio-plugin` | planned (wave 3) | |
| `fio-render` | planned (wave 3) | contract first, then Classic, then HD_High |
| `fio-app` | in progress | desktop window + map viewer; delegates Play session ownership to `fio-sim`; editor and Android remain planned |
| `fio-diff` | planned | `trace_play.py`-compatible digests |

**Workspace CI result (verified 2026-12-12, Rust workspace run #48):**
`cargo fmt --check` on changed Rust files, `cargo check --workspace --all-targets`,
and `cargo test --workspace --all-targets` all passed. The test run reported
**646 passed, 0 failed across 50 test targets**.

**Integration debt**: consolidated — `OutputConnection` (lossless: non-string authored field values are kept for `to_dict`) and `StoreRegistry` live only in `fio-logic`, the mass migration only in `fio-format`; `fio-entities` depends on both and re-exports. Remaining: `drop_play_state` in both `fio-format` and `fio-geometry` (idempotent, so the load pipeline is correct, just redundant; differences on malformed `original_pos` documented in `fio-format/src/level.rs`). `fio-physics::grid::sync` should switch to the new `journal::SHAPE` flag instead of recomputing bounds to detect shape edits. Process-global state is limited to three monotonic atomic counters (staleness stamps / id seeds), safe across multiple worlds.

## Known deviations from Python (to fix)

* `fio-logic` dispatcher treats a text target id `"0"` as an id; Python's
  `if target_id:` would fall back to the name only for a *falsy* held value.
* `fio-format` `int()` emulation treats U+001C–U+001F as whitespace; CPython
  does not (`float()` already fixed).
* `drop_play_state`: a string `original_pos` such as `"123"` is indexed by
  character in Python (`[1.0, 2.0, 3.0]`); Rust leaves `pos` alone.
* Simultaneous trigger enter/exit order is hash-dependent in Python and
  fixed (player, props, monsters, by x) in Rust.

## Differential testing

Python reference generators live in `diff/python/` (pytest modules).
Fixtures are present under `diff/fixtures/{entities,format,geometry,logic,physics}`.
To regenerate, from the Python checkout root:

```bash
python -m pytest fio-rs/diff/python -q
```

Rust tests that consume `diff/fixtures/**` skip when the fixtures are absent.

### Fixture environment: plugins are loaded

The repository's root `conftest.py` (`_plugins_loaded_before_isolation`,
session-scoped, autouse) calls `plugins.manager.load_plugins()` before any
test. Every fixture is therefore emitted with **all shipped plugins
registered**, and Rust differential tests must compare against
`Registry::core` + `register_shipped_plugins`, not `Registry::core` alone.

The entity diff test used to compare against a core-only registry. That made
plugin records (e.g. `BigWorldSettings` in `BigWorld_streaming_test.json`,
`Office_1970s*.json`) come out as `UnresolvedThing`s, which caused all three
reported symptoms:

* **int vs float `pos`** — `UnresolvedThing.to_dict` writes
  `[float(v) for v in self.pos]` (`editor/things.py:527-529`), while a resolved
  `Thing` keeps `pos` exactly as authored (`[0, 32, 0]`). Rust already
  mirrors both paths; the test was simply on the wrong one.
* **missing `editor_streaming=true` / `terrain_stream=false`** — an
  unresolved record is verbatim; the resolved class `setdefault`s every
  `plugins/bigworld/config.py::FIELDS` default, appending fields an older
  saved record lacks. The Rust BigWorldSettings class already had all 11
  fields with the correct defaults and order.
* **`fresh_defaults_match_python`** — plugin classes appear in Python's
  `ENTITY_TYPES` and could not be constructed by a core-only registry.

Fixing the registry then showed one real Rust bug, now fixed:
DeathmatchFlag's `sprite_path` is `str(Path(__file__).parent / 'sprites' / f)`
in Python, an absolute, resolved path. `EntityEnv::from_project_root` now sets
`plugin_dir` to the canonical `<root>/plugins` (native separators, Windows
`\\?\` prefix stripped). `EntityEnv::default()` keeps the relative
`plugins`. The fixture generator records checkout-specific plugin sprite paths as
`$PROJECT_ROOT/plugins/...`, and the Rust differential test applies the same
normalisation. This preserves exact path parity beneath the project root
without embedding a developer machine's absolute checkout path.

## Milestone 2A — Play session ownership

* `fio-sim::session::PlaySession` owns the first-person player, collision grid, session entity index, input latch, fixed-step accumulator and reversible runtime-write log. The native app imports it directly; `fio-app::play` remains a compatibility re-export.
* Start initialises the entity index and LogicState stores, resets per-session connection fired flags and rejects nested sessions. Stop clears latched input, restores logged runtime writes according to `StopPolicy`, then returns the world to Edit.
* Held keys are sampled for every tick; mouse deltas accumulate until consumed; use/shot/weapon-slot edges are consumed once and retained via `drain_actions` for the upcoming gameplay schedule. Catch-up is bounded at eight ticks per rendered frame.
* Tests cover authored-world restoration, nested-session rejection, deterministic 360-tick results under two frame partitions, bounded catch-up, one-shot input consumption and the existing angle/movement contracts.
* Scope is intentionally limited: this does not yet implement the full Python gameplay tick order, I/O handlers, movers/doors, combat, monster AI or render-table publication.


## Milestone 2B — I/O dispatcher, triggers and gameplay tick

* fio-sim::PlaySession now owns a fio_logic::IoManager for the entire Play session. The app still presents the camera/window; it does not construct, update or own a gameplay dispatcher.
* WorldIoHost is the concrete IoHost/TriggerHost adapter. It resolves entity names, IDs and groups against EntityIndex, exposes live brush/Thing properties and connections, and routes runtime property writes through WriteLog before committing them to fio-world. The trigger host reads bounds from the same brush geometry used by the world and samples the player plus enabled physics props/monsters.
* Play start registers the Rust input handlers, rebuilds the trigger index, initializes session LogicState stores, resets connection/trigger state and arms authored start-on timers.
* Each fixed tick now delivers queued/delayed I/O, advances LogicTimers and light fades, updates the existing player physics, then polls trigger contacts and consumes the use-key edge. World writes are flushed and the collision grid is synchronized when the host reports changes.
* The end-to-end regression test authors a trigger connection with a delay, enters its bounds during Play, and verifies that its OnStartTouch output reaches the native LogicState.SetValue handler and updates the session store.
* Scope remains deliberately partial. Mover/door motion is not yet scheduled; host-specific door, camera, GUI, console and other Handler::Host inputs are not implemented; hurt triggers do not yet change player health; plugin trigger events, use prompts, dolly/cinematic behaviour and console commands are no-ops; combat, pickups, portal transit, gravity, monster AI/physics, physics-body simulation and renderer publication remain later work. Physics-prop/monster trigger contacts are position-based only.
* Validation status (2026-12-12): PR #170 run [#48921432867](https://github.com/ViciousSquid/Fio/actions/runs/48921432867) failed at `rustfmt --check` in `crates/fio-sim/src/host.rs`; compilation and tests were skipped. The six reported formatting changes have been applied in commit [`706a68e`](https://github.com/ViciousSquid/Fio/commit/706a68e9efc154d9068089b2931a2eff7811d7d4). A fresh Rust workspace run [#48921691974](https://github.com/ViciousSquid/Fio/actions/runs/48921691974) was pending when this status was written; do not claim 2B CI green until formatting, workspace compilation and all tests pass.

## Next step — Milestone 2C: runtime movers and doors

The next implementation milestone is to make authored mover and door brushes move during Play, using the runtime-transform contract that already exists in `fio-physics`.

* **Current seam:** `PlaySession` collects mover and door brush handles, but currently passes `Still` to both `SpatialGrid` population/synchronization and the player's `Scene`. Consequently those brushes remain at their authored transforms. `fio-physics` already defines `MoverRuntime` and `RuntimeTable`, and `SpatialGrid` already refreshes mover/door rows when the runtime generation changes.
* Add a session-owned mover runtime that stores transforms separately from authored brush records and advances them deterministically at the fixed 60 Hz tick.
* Connect the existing `fio-logic` door/mover `Handler::Host` inputs to that runtime: open/close/toggle/stop/reverse, speed changes, and path-target/path-node movement where supported by the Python reference. Keep property-setting inputs distinct from actual motion.
* Advance I/O first, apply resulting motion commands, then update mover transforms before player collision and trigger sampling. Pass the same runtime view to the player `Scene` and every `SpatialGrid::sync`; bump its generation whenever a transform changes.
* Preserve authored geometry: runtime transforms must not bake motion into the map's brush records. Stopping Play must discard runtime transforms and leave the authored world unchanged.
* Add deterministic tests for command-to-motion, stop/reverse and path movement, moving-brush collision/grid refresh, and Play-stop restoration. Include an end-to-end trigger-to-door test so the 2B I/O path demonstrably actuates a moving world object.
* **Completion gate:** compare mover trajectories and I/O outputs against the Python implementation or generated differential fixtures; run formatting, workspace compilation and the full workspace test suite in CI.

## fio-app (MVP window)

* `crates/fio-app`: winit 0.30 window + wgpu 31 surface, clears to a dark background each frame; handles resize (surface reconfigure, zero-size ignored) and close; `--frames N` renders N frames then exits.
* Verified: `cargo check --workspace --all-targets`, `cargo test --workspace` pass; `cargo run -p fio-app -- --frames 5` printed "rendered 5 frames". Visual output was not inspected by eye.
* Not done: map loading / map info (fio-world is a dependency but unused), the Classic palette (no Classic colour exists in the Rust crates, so `CLASSIC_BG` in `gfx.rs` is a placeholder dark colour), HD_High, Android, plugins, editor.

## fio-app map viewer (verified)

* `fio-app` loads a shipped map via `fio_world::load::load_map` (core registry + shipped plugins) into the authoritative `World`, solves each brush with `fio_geometry::brush::get_shape`, and fan-triangulates face rings into one vertex/index buffer (pos, normal, hash-of-texture colour; no real textures). Skipped: hidden/disabled/trigger/water/fog/gravity/clip/nodraw brushes, tool-texture faces, curves/patches (not drawn yet).
* Perspective camera (60 deg, Y up), Depth32Float depth buffer, one directional light plus ambient, no back-face culling. WASD + Space/Shift move, mouse-look after left click, Esc releases the cursor. Resize recreates the depth buffer. Camera starts at the first PlayerStart, else from map bounds.
* Run from `fio-rs/`: `cargo run -p fio-app -- [--map ../maps/X.json] [--frames N]` (default `../maps/Simple_Map_Test.json`). With `--frames`, the last frame is read back and colour stats are printed.
* Results: `Simple_Map_Test.json`: 9 brushes (8 drawn), 3 things, 192 vertices, 288 indices; readback 6 unique colours, 89.5% of pixels differ from the corner pixel. `Office_1970s.json`: 9406 brushes (9185 drawn), 220440 vertices, 330660 indices; 32 colours, 54.6%.
* `cargo check --workspace --all-targets` and `cargo test --workspace` pass.
* Not verified: appearance (no screenshot inspected, only pixel statistics), winding/orientation visually, interactive input (WASD/mouse not exercised), eye height relative to PlayerStart. Background is still a placeholder dark colour, not a real Classic value. No textures, patches, entities or map lighting.
