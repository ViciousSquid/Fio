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
| `fio-sim` | in progress (Milestones 2A–2H implemented) | Session-owned `PlaySession`, I/O dispatch/triggers, linear movers, sliding/swing doors, PathNodes, platform carrying, obstruction/give-way; mover/door transforms publish through `TransformTable`; live app consumption and journal-driven brush refresh are wired. Remaining: visual validation on real maps, second-player blockers, savegame motion restore, streaming/parking, combat/AI/rigid-body integration. |
| `fio-ai` | in progress (agent) | MonsterTable + monster AI, MT19937 parity for `random`/`numpy.random` |
| `fio-render` (data side) | in progress | 6 tests; typed columns, interning, Python compatibility helpers, and the new `bounds`/`rot` transform projection are compiled and tested; full material/geometry frame-table resolution and GPU backends remain unimplemented |
| `fio-plugin` | planned (wave 3) | |
| `fio-render` | planned (wave 3) | contract first, then Classic, then HD_High |
| `fio-app` | in progress | desktop window + map viewer; delegates Play session ownership to `fio-sim`; editor and Android remain planned |
| `fio-diff` | planned | `trace_play.py`-compatible digests |

**Workspace CI result (verified 2026-12-12, run 48928202934 at commit `448ad53`):**
`rustfmt --edition 2021 --check` on changed Rust files, `cargo check --workspace --all-targets`,
and `cargo test --workspace --all-targets` all passed. The test run reported
**668 passed, 0 failed across 50 test targets**.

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
* Validation status (2026-12-12): PR #170 workflow [#48922158792](https://github.com/ViciousSquid/Fio/actions/runs/48922158792) passed `rustfmt --check`, `cargo check --workspace --all-targets`, and `cargo test --workspace --all-targets` on code commit [`c472d61`](https://github.com/ViciousSquid/Fio/commit/c472d61287f7bf82112f64380e7ac8cb88113648). The test run reported **647 passed, 0 failed across 50 test targets**. The regression fixture now uses the LogicState `SetValue` assignment syntax `count=1`; the earlier `count,1` string addressed a different key and left the asserted value unchanged.

## Milestone 2C — sliding motion, PathNodes and platform carrying

* fio-sim::MoverSystem owns repeatable linear movers and sliding doors for one Play session. It publishes displaced brush centres through fio-physics::RuntimeTable; authored pos fields are not rewritten.
* Movers follow Python LinearMovers._one: speed/distance progress, cubic ease-in-out, endpoint clamping, direction reversal and OnFullyOpen / OnFullyClosed outputs. Sliding doors follow Doors._one: directional linear travel, open timer, closing transition and OnOpen, OnClose, OnFullyOpen / OnFullyClosed outputs.
* Path-following follows LogicMovers._update_mover_path: FollowPath traverses the PathNode chain, honours node speed multipliers and waits, and fires OnPathNodeReached, mover OnFullyOpen, and node OnMoverArrived synchronously. A terminal node fires OnFullyClosed.
* MoveToPathNode starts from the mover's current runtime centre, replaces an in-flight route, ignores that node's next-node and wait settings, then stops at the requested position and sets start_on=false. Unknown target names are ignored. StopPath holds the current pose.
* Grounded-player carrying follows mover_table._carry: each translation delta is applied to the player only when their ground_object is that mover or door. PathNode movement carries the player before node-arrival outputs; ordinary mover and door transitions retain their Python output-before-carry ordering.
* Runtime transforms feed both SpatialGrid and the player's Scene. Stopping Play discards the transform table and the reversible write log restores authored properties.
* Tests cover mover easing/endpoints, sliding-door direction/lip/reverse, direct-stop and chained PathNode motion, retargeting mid-journey, unknown nodes, grounded-player carrying, and trigger-driven door/elevator travel.
* Deferred: live reindex/parking; mover renderer-table publication; savegame motion restore. Swing-door mechanics are tracked in Milestones 2D and 2E below.
* Validation: commit 1551892 passed formatting, cargo check --workspace --all-targets, and cargo test --workspace --all-targets; GitHub Actions run 48924873499 reported 657 passed, 0 failed across 50 test targets.

## Milestone 2D — swing-door hinge transforms (validated)

* Swing doors share the Python `swing_settings` rules, including the full 1–180 degree clamp, min/max hinge end, thin-axis detection and fixed/away side selection.
* The opening direction is selected from the player position when an away-mode door starts opening; the chosen side is held until the leaf returns to its authored pose.
* Door speed is measured at the free edge: `2 * max(half_x, half_z) * radians(max_angle)`, matching `LogicMovers._init_doors`.
* Python `Doors._swing_pose` is ported into a Y-axis `Runtime::spun` transform about the hinge face. Authored brush geometry remains unchanged; the existing runtime placement and collision transform path receives the live centre and angle.
* Rust regressions mirror the corresponding `tests/logic/test_swing_doors.py` cases: opening away from either side, fixed-side opening, hinge pose, rotated AABB half-extents, free-edge speed and return to authored pose. `fio-physics::travel_range` files swing doors for their full sweep and now clamps at Python's 180-degree maximum.
* Validation: commit `25e2c05` passed changed-file formatting, `cargo check --workspace --all-targets`, and `cargo test --workspace --all-targets`; 662 tests passed, 0 failed across 50 targets (Actions run `48926085724`).
* Deferred: renderer-table publication and savegame motion restore. Player carrying remains translation-only, matching the Python `_carry` path.

## Milestone 2E — swing-door obstruction and give-way (validated)

* `MoverSystem::give_way` runs after movers and before the door walk, matching `MoverTable.tick_doors`: each door is tested at its next progress value before that tick moves it.
* Sliding doors predict their next translated AABB; swinging doors use the same hinge-pose calculation and rotated half-extents as the movement path. The player-hull overlap uses Python's strict overlap test with `TOUCH = 0.01`; a player standing on that door is exempt, and a player with physics disabled is omitted from the blocker set.
* An opening door whose next pose intersects a player stops and remembers that it is waiting. It resumes automatically, without another `OnOpen`, when the sweep clears. A closing door whose next pose intersects a player reverses to Opening and fires `OnOpen`; closing leaves with a shared non-empty `door_link` reverse together.
* `PlaySession` builds the blocker from the primary player's current hull before player physics, calls give-way after mover advancement, and dispatches the resulting outputs before advancing any doors.
* Regression coverage includes swing-door wait/resume, physics-disabled resume, closing reversal, rider exemption, sliding-door obstruction, and linked double-door reversal. The Python oracle is `Doors.give_way` / `_in_the_way` in `engine/mover_table.py` and the order in `LogicThread._tick_play_mode`.
* Validation: commit `448ad53` passed changed-file formatting, `cargo check --workspace --all-targets`, and `cargo test --workspace --all-targets`; **668 passed, 0 failed across 50 targets** (Actions run `48928202934`).
* Deferred: a second-player hull is not yet available in the Rust session; renderer-table publication/parking and savegame motion restore remain outstanding.

## Milestone 2F — mover/door transform-column publication (implemented; app wiring remains)

* Added `fio_render::TransformTable`: dense C-order `bounds` (`f64`, centre + half-extents) and `rot` (`f32`, axis + degrees) columns, generational `Handle`→slot mapping, rebuild generation, sticky `turning`, and a bounded 64-write change log that tells stale readers to refresh.
* Added `MoverSystem::publish_render_table` and the public `PlaySession::publish_render_table` entry point. Movers write centre + rotation; sliding doors write centre without overwriting rotation; swing doors write centre + Y-axis rotation. Doors are published after movers, matching Python's shared-row precedence. Rows return to authored centres and zero rotation at rest. Authored `World` brush records are not mutated.
* Oracle: `engine/mover_table.py::MoverTable.publish`, `engine/render_table.py` (`bounds`, `rot`, transform log), `tests/logic/test_swing_doors.py::test_the_renderer_is_handed_the_leaf_turned_on_its_hinge`, and `tests/brush_model/test_mover_publication.py`.
* Rust tests cover stable slot lookup, transform writes/no-op writes, optional rotation preservation, change-log overflow, mover/sliding-door/swing-door publication, and return-to-authored pose. **GitHub Actions run 48929286312 passed:** formatting, `cargo check --workspace --all-targets`, and `cargo test --workspace --all-targets`; **671 passed, 0 failed across 50 targets** (commit `f26aaa392d6d9321c913cb732d2aff103cdc1d77`).
* Scope: this is the transform-column projection, not the complete renderer table. It is not yet wired into the `fio-app` frame/draw loop. Full material/geometry table resolution, row-cache/dense-dirty optimisation, row reindexing during live world edits, parking/streaming, GPU consumption, and savegame motion restore remain separate work.

## Milestone 2G — live app transform consumption (implemented; visual validation pending)

* The map viewer now records a brush-row slot and the authored AABB centre on every emitted vertex. Static mesh geometry remains unchanged; a mover or door pose is no longer baked into or written back to the mesh.
* `fio-app` owns a `TransformTable` built in BrushStore row order. After each fixed-step advance, it calls `PlaySession::publish_render_table` before drawing. Stopping Play rebuilds the table from authored World poses, so the next frame returns to rest.
* `fio-app::Gfx` exposes the table as a read-only vertex-stage storage buffer. Its 32-byte row is centre vec4 + axis/angle vec4; changed rows are uploaded from `TransformTable::changes_since`, contiguous slots are coalesced, and a generation/row-count change refreshes the full buffer.
* The vertex shader applies centre displacement to translations and Rodrigues axis-angle rotation to positions and normals. This matches Python's `RenderTable.bounds` / `rot` convention and the mover publication order: the centre follows the hinge arc while the spin turns the leaf about its authored centre.
* `mapview::transform_vertex` is the CPU reference for the WGSL operation. Tests cover translation, a 90-degree Y-axis swing pose (including normals), the Python `MIN_AXIS = 0.001` degenerate-axis guard, and the rule that any non-zero angle is retained.
* Not yet verified: interactive visual appearance on a real map or a door/lift driven through the complete app input path. The viewer still builds one static brush mesh at load; live editor geometry changes/reindexing and the full material/geometry frame tables remain later work.

## Milestone 2H — journal-driven live brush refresh (implemented; Rust workspace CI passed)

* `fio-app` subscribes to `BrushStore`'s existing `ALL` change journal and remembers the current brush-row count as a conservative structural fallback; entity-store epoch changes are deliberately ignored.
* Before each draw it drains the journal. Brush additions/removals, transform edits, geometry/size/patch edits, visibility changes, and material/property changes invalidate the render projection. Journal overflow also forces a rebuild.
* An invalidation rebuilds the dense `TransformTable` and static brush mesh together, then replaces the GPU vertex/index buffers. The frame subsequently calls `PlaySession::publish_render_table` again, so active lift/door runtime poses are not lost when the authored projection is rebuilt.
* The brush row count is checked as a conservative fallback, while every brush add/remove is also journalled. A same-count add/remove batch is therefore still detected, but entity-only structural edits do not rebuild the brush mesh. No correctness dependency is placed on a particular row surviving a compaction.
* Python oracle: Rust brush journal/change-kind behavior is checked against `engine/change_journal.py` and `engine/render_table.py::RenderTable.begin_frame/_refresh_in_place`; runtime transforms still follow `engine/mover_table.py::MoverTable.publish` and `engine/render_table.py`'s `bounds/rot` columns. Rebuilding is deliberately coarse-grained at this stage.
* Tests cover a shape edit, a new brush row, a same-count add/remove batch, an entity-only add (no brush invalidation), empty journal batches and journal overflow. Fine-grained per-brush geometry rebuilding remains deferred until correctness is established.
* Validation on commit `6b5b035`: Rust workspace GitHub Actions passed formatting, `cargo check --workspace --all-targets`, and the full workspace test suite — 678 passed across 50 targets, 0 failed.

## Milestone 2I — end-to-end mover mesh transform parity (implemented; CI passed)

* Added a headless integration test in `fio-app::mapview` that advances a lift through the Rust `MoverSystem`, opens a swing door, publishes both poses through `PlaySession`'s underlying `TransformTable` contract, then applies the transforms to every vertex in the static mesh.
* The lift's 60-tick pose is checked against Python `LinearMovers._one` easing (progress 0.375, eased displacement 54). The swing leaf's fully open centre and +Y 90-degree rotation are checked against Python `Doors._swing_pose` / `MoverTable.publish`. Vertex and normal transforms follow `brush_placement.rotation_matrix` around the authored centre.
* The test also asserts that publishing runtime poses never mutates the authored `World` records. It is headless and does not require a GPU or window.
* GitHub Actions Rust workspace run [48940094356](https://github.com/ViciousSquid/Fio/actions/runs/48940094356) passed formatting, all-target compilation and the full workspace test suite. This closes the CPU-side mover-to-mesh contract; actual on-screen appearance and frame-time profiling on the office map remain manual visual checks.

## Milestone 2J — row-local brush mesh refresh (implemented; CI passed)

* `mapview::build_mesh` now records one contiguous vertex/index range and bounds record per BrushStore row.
* A journal batch is resolved from stable brush slots to current dense rows. A brush-only structural epoch distinguishes add/remove/reorder from entity changes, including same-count add/remove batches and slot reuse.
* Same-topology brush edits rebuild only the affected row's CPU geometry, patch its existing vertex/index ranges, and upload only those byte ranges to wgpu. A vertex/index-count change, structural edit, deleted slot, or journal overflow leaves the mesh untouched and takes the full-rebuild fallback.
* `TransformTable::refresh_authored` refreshes the changed row's authored centre/extents without changing the slot generation, logs the changed transform row, and clears runtime spin before Play republishes live mover/door poses later in the frame.
* Oracle: Python `RenderTable.begin_frame` / `refresh_rows` / `refresh_transforms` in `engine/render_table.py`; the Rust path deliberately retains a full rebuild fallback wherever row identity or topology cannot be preserved.
* Tests cover same-topology row isolation, atomic fallback on visibility/topology changes, stable transform-row refresh, deleted slots, journal overflow, and brush-only structural epoch tracking. GitHub Actions Rust workspace run [48940094356](https://github.com/ViciousSquid/Fio/actions/runs/48940094356) passed formatting, all-target compilation and the full workspace test suite.

## Milestone 2K — grouped brush followers (implemented; CI passed)

* Python oracle: `engine/logic_groups.py::attach`, `_leader_of`, and `LogicGroups.follow`; grouped non-moving brushes inherit their leader's runtime translation and spin while their authored records remain unchanged. Doors take precedence over movers as group leaders.
* Rust Play temporarily marks grouped non-leader brushes as mover rows through the session's internal `WriteLog`, then derives each follower pose from its leader's current transform and authored offset. Stop restores the original brush properties.
* Regression fixture: the shipped `maps/Elevator_Test.json`, specifically the `LiftCar` group (`Lift`, walls, rails, lamps and tablet). The session test now checks all seven non-leader follower brushes under both translation and +Y 90-degree rotation, verifies authored positions remain unchanged, and confirms restoration on Stop.
* Deferred within the broader Python contract: grouped entities/lights, model collision proxies, rider carrying on a follower, and conservative filing ranges for path-driven groups.
* Validation: GitHub Actions Rust workspace run [49008529845](https://github.com/ViciousSquid/Fio/actions/runs/49008529845) passed changed-file rustfmt, `cargo check --workspace --all-targets`, and `cargo test --workspace --all-targets`. The full LiftCar follower translation/rotation/Stop regression is included in the next run.

## Milestone 2L — grouped entity and light carriage (implemented; CI passed)

* Python oracle: `engine/logic_groups.py::carried_entities` and `LogicGroups.update`. A Thing with a matching `brush_group` follows that group's mover/door at its authored offset; leader spin rotates the position offset, but the Thing's own facing is unchanged.
* `MoverSystem` now captures eligible Thing handles, authored positions and leader-relative offsets at Play start. After movers and doors advance, it updates `ThingStore.pos` and journals position changes. Grouped entities with a truthy `parent_mover` are excluded; lights with a non-empty `path_target` are left to their light-path system; unmatched/ungrouped Things remain still.
* `PlaySession::stop_with_policy` restores every carried Thing to its authored position under either Stop policy. Default positions match Python `Thing.__init__`'s `[0, 0, 0]` when a map omits `pos`.
* Tests cover lift translation and Stop restoration through a real `PlaySession`, a 90-degree leader spin with unchanged entity facing, and the parent/path/unmatched-group exclusions.
* Deferred: model collision-proxy carriage and rider carriage on a model/follower; entity/light drawing is not yet part of the native viewer, so this milestone proves simulation data parity, not visible light rendering.
* Validation: [GitHub Actions Rust workspace run 49015362948](https://github.com/ViciousSquid/Fio/actions/runs/49015362948) passed changed-file rustfmt, `cargo check --workspace --all-targets`, and `cargo test --workspace --all-targets` at code commit `6ac06f4ec171a36131eb8aecefef9ad0b5206bcc`.

## Milestone 2M — grouped model collision-proxy carriage (implemented; CI passed)

* Python oracle: `engine.logic_collision.LogicCollision.build_model_collision_brushes`, `model_world_box`, and `engine.logic_groups.CarriedModels`. Rust Play now creates a temporary collision-only World brush for each eligible grouped static `Prop` before `SpatialGrid::populate`, so the normal player collision grid files and queries the proxy.
* AABB mode uses the model's OBJ vertex bounds with the Python float32 origin correction, model rotation/scale basis, and explicit `collision_size` override. An explicit collision size remains valid for a billboard; a billboard without that override has no model-derived collision. Unsupported or unreadable model formats use the 64-unit fallback box.
* Mesh mode reads OBJ vertices and builds a bounded convex hull (at most 40 points) because the current Rust player-collision pipeline consumes convex brush planes. This is a useful convex-prop proxy, **not exact concave triangle-mesh parity** with Python's arbitrary OBJ triangle mesh.
* After group entity carriage, the collision brush receives the same translation delta as its Thing; its own orientation is not changed. The proxy is filed for the static leader's bounded travel. Path-driven leaders are skipped in this slice.
* Physics entity types (`prop_physics`) and Props with model-local `Rotate` are not given this translation-only proxy; their separate body/pivot paths remain follow-up work. Rider carriage on model proxies/followers is also deferred.
* Temporary proxies are tagged `_group_model_proxy`, excluded from native viewer mesh generation, and removed (with their runtime transforms) on Play Stop. The carried Thing is restored to its authored position.
* Regression coverage: real `Oil_Drum.obj` AABB and convex-hull construction; both proxy modes moving with a lift through the actual spatial grid, with row-bounds and vertical-column checks; exclusion of `prop_physics` and model-rotating Props; Stop cleanup; explicit billboard collision-size override; and viewer invisibility for temporary collision brushes.
* Validation: [GitHub Actions Rust workspace run 49018565743](https://github.com/ViciousSquid/Fio/actions/runs/49018565743) passed changed-file rustfmt, `cargo check --workspace --all-targets`, and `cargo test --workspace --all-targets` at code commit `aacc759160360d9a4fba09ca696235c8f3af35e1`.

## Next step — exact model mesh collision and riders

Replace the convex-hull approximation with a collision representation that can retain concave OBJ triangles without pretending they are convex; then carry a player standing on a grouped model/follower with the same surface motion. Keep model-local `Rotate` pivots and path-driven proxy filing as distinct follow-up slices.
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
