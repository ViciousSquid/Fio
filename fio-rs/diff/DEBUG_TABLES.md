# Debug Tables: Python's export as the oracle

(Python Fio and its scripts named here were deleted on 2026-12-24; last in `5c9c59b3`.)

Python's Debug > Debug Tables (`tools/debug_tables.py`) exports a
`fio-debug-tables-v1` zip. Rust writes the same zip (`fio_sim::debug_tables`),
so the two are compared table by table, column by column, on the same map
after the same input.

## Running it

From the repository root (the Python checkout):

```bash
# Python (the oracle): Edit, or Play after N ticks of tools/trace_play.py's input
PYTHONHASHSEED=0 xvfb-run -a -s "-screen 0 1600x1000x24" \
  /opt/fio-venv/bin/python fio-rs/diff/python/export_debug_tables.py \
  --map maps/gravity_test.json --ticks 120 --out py.zip \
  [--select-thing N | --select-brush N | --select-id ID] [--camera x,y,z,yaw,pitch]

# Rust, headless, same map and same input (either of these)
fio-rs/target/release/fio-app --map maps/gravity_test.json \
  --debug-tables-export rs.zip --play-ticks 120 [--select-thing N]
fio-rs/target/release/fio-diff export-tables maps/gravity_test.json rs.zip --ticks 120

# compare (exit 1 on a difference beyond the tolerances)
fio-rs/target/release/fio-diff tables py.zip rs.zip [--atol 1e-6] [--rtol 1e-6] [--ignore T/c,...] [-v]
```

`fio-app --frames N --debug-tables-export rs.zip` (windowed, under Xvfb) exports
the app's own state after its last frame instead, with the renderer
statistics and GPU pools in `pipeline.txt`. In the app, Debug > Debug Tables
has Python's tabs, FOLLOW SELECTION and Export.

The Python script starts the real editor (`tests/helpers/session.py`), with
`trace_play`'s pinned clock and seeds, opens `DebugTablesWindow` and runs its
own `export_snapshot`, answering the save dialog with `--out`. Nothing in the
Python tree is changed.

The cargo test `fio-diff/tests/debug_tables.rs` compares the committed Python
exports under `diff/fixtures/debug_tables/<map>_t<N>.zip` with Rust's and
ratchets `diff/debug_tables_parity.json` (a column listed as agreeing that
stops agreeing fails; `FIO_DIFF_BLESS=1` raises it). To add a fixture, run
the Python script with `--out fio-rs/diff/fixtures/debug_tables/<map>_t<N>.zip`.

## What the comparison does

* Only the live rows (`memory.json`'s `count`) are compared, so the capacity
  either side allocated does not matter.
* Rows are matched by authored id (`row_ids.json`: each table's id per live
  row, from `slot_of_id`; written by both headless exporters, not part of
  Python's own Export). A row with no id on one side pairs, in row order,
  with a row left over on the other (Python's Soma index has no id for a
  brush body; Rust gives it its brush's).
* Floats: equal within `atol + rtol * max(|a|, |b|)` (default 1e-6 each),
  NaN equals NaN. Integers and booleans exactly. A dtype mismatch with equal
  values is reported as DTYPE.
* Slot lists (`*_slots`, `*_rows`) are compared whole, in order.
* A table or column only one side has is listed, not failed.

## Format deviations (Rust)

* RenderTable and EntityTable are exported at their live row count (Rust
  keeps no spare capacity); the other tables at their allocated capacity
  (MonsterTable: Python's 16-then-doubling rule, as ported).
* `visible_brush_slots.npy` and `KeyMicroscope/*` are absent: Rust culls on
  the GPU by triangle chunk and draws per texture with multi-draw, so it has
  no per-brush visible set or logical render keys (better: no CPU per-brush
  frustum pass per frame). `key_microscope.json` says so.
* `pipeline.json` has Python's keys; timings are the app's (`tick`, `paint`,
  `frame`), zero headless; `producer: "fio-rs"` is added (in the manifest
  too).
* `row_ids.json` is added (both sides).

## Column mapping

Equal = same name, dtype and trailing shape, same meaning; compared.

### RenderTable (`engine/render_table.py` / `fio-sim::brush_table`)

| Python | Rust | |
|---|---|---|
| `bounds` f64[6], `rot` f32[4], `hidden` bool | same (`brush_bounds`, `brush_rot`, `brush_hidden` of the published frame) | equal |
| `_shown_mask` bool, `_shown_slots` i64 | derived from `hidden` (`shown()`) | equal |
| `class_bits`, `tex_name_id`, `uv_scale`, `uv_angle`, `uv_shift`, `uv_natural`, `uv_has_scale`, `colour`, `glow_colour`, `geo_epoch`, `geometry_id`, `water_*` (6), `glass_color`, `glass_params`, `fog_color`, `fog_params`, `dynamic_slots`, `gui_slots`, `emissive_slots`, `_emit_colour`, `_emit_params`, `geometry_serial` | — | missing in Rust: the cold (material/classification) columns are not published as a table (the app derives what it draws per brush into its GPU pools, `fio-app::scene`) |

### EntityTable (`engine/entity_table.py` / `fio-sim::entity_table`)

| Python | Rust | |
|---|---|---|
| `pos` f64[3], `class_bits` u16, `hidden`, `sprite_size` f32[2], `render_alpha` f32, `sprite_fixed_yaw` f32, `sprite_key_id` i32, `monster_angle` f64, `model_recipe_id` i32, `model_base_matrix` f32[16], `all_slots` i32 | same | equal (the ten `trace_play` columns, and `all_slots`) |
| `light_*` (11), `portal_*` (12), `effect_*` (21), `probe_radius`, `sprite_wound`, `sprite_overlay`, `pickup_*` (8), `sprite_direction_ids`, `monster_alert`, `model_normal_matrix`, `model_scale`, `model_turnable`, `light_slots`, `portal_slots`, `monster_slots`, `path_node_slots`, `effect_slots`, `_poll_slots`, `_alert_rows`, `_pickup_rows`, `_pickup_spin_rows`, `_pickup_lit_rows` | — | missing in Rust: not published as table columns (the app reads lights, portals, effects and pickups for drawing on its own side) |

### MonsterTable (`engine/monster_table.py` / `fio-ai::table`)

| Python | Rust | |
|---|---|---|
| `pos`, `team`, `hidden`, `disabled`, `dead`, `awake`, `triggered`, `wake_on_sight`, `can_hear`, `flying`, `sprite_height`, `mass`, `shoot_timer`, `anim_timer`, `in_sight`, `vel_y`, `target`, `target_pos` f32[3], `portal_via`, `dist_sq` f32, `ground_y`, `mode` u8, `ray_cast`, `fired` | same | equal (24) |
| `g_volume`, `g_grace`, `g_cell` i64[2], `g_cellvol`, `g_active`, `g_axis`, `g_scale`, `g_sprite`, `g_vel`, `g_floor`, `g_probe`, `g_probe_ver`, `g_floor_moving` | — | missing in Rust: monsters in gravity volumes (`engine/monster_gravity.py`) not ported |

In Edit Python exports an empty MonsterTable (the AI exists, no rows); so does
Rust.

### SomaRows (`engine/physics/soma.py::_COLUMNS` / `fio-physics::soma`)

All 45 columns, same names (`_rows.` dropped, as Python's export does), same
order and dtypes (`kind` i64, `_tier` i8, `_support` i64), from
`Soma::debug_columns` (`soma/debug_rows.rs`). Equal except as listed under
findings.

### GravityVolumes (`engine/gravity_volumes.py` / `fio-physics::gravity_volumes`)

All 12: `lo`, `hi`, `down`, `target_down`, `enabled`, `strength`, `scale`,
`blend_time`, `reorient`, `affects` i8, `phase` i8 (0 none, 1 out, 2 in,
3 ramp), `size`. Equal. Present in Play only, on both sides.

### PortalSight (`engine/portal_sight.py` / `fio-sim::portals`)

`a_pos`, `b_pos`, `a_basis` f64[3,3], `b_basis`, `half_w`, `half_h`,
`monsters_via` i32: built from `Portals::open_pairs` (Rust has no sight table
of its own; the AI does not see through portals yet) and the MonsterTable's
`portal_via`. Equal. Present in Play only, on both sides.

### TerrainTable (`engine/terrain_table.py`)

What the 3D view draws (`fio_sim::debug_tables::terrain_table`, from
`TerrainView::ground`): one row per chunk, with Python's columns but
`version`, `seq` (builds are swapped in whole, by id) and `heights` (the
grids are left out of the copy). Every terrain of the map is in the one
table, by the Rust-only `terrain` column; Python shows the first. Rows are
packed, so `live` is always true. A headless export has no view and so no
table.

## Results (2026-12-16)

Maps × Edit / Play after 120 and 600 ticks of `trace_play`'s input. "Equal"
counts columns both sides have and agree on.

| Map | Edit | Play 120 | Play 600 |
|---|---|---|---|
| conference_room | same (40) | same (40) | same (40) |
| physics_test | same (40) | 82 equal, 3 differ (Soma `_hold_*`) | same as 120 |
| gravity_test | same (40) | 96 equal, 8 differ | 96 equal, 8 differ |
| Portal_Test | same (40) | same (47) | same (47) |
| MonsterTest | same (40) | same (40) | same (40) |
| Office_1970s | 37 equal, 5 differ (resident set) | 75 equal, 10 differ | — |

Findings (for the lanes that own them):

1. **Soma `_hold_at` / `_hold_turn` / `_hold_q`** (every map with bodies):
   rows never held are NaN / identity quaternion in Rust, zeros in Python.
   Never read while not held; a representational difference.
2. **gravity_test, monster in the gravity volume** (Walker,
   `c5094841`): Python's monster falls to the ceiling (y 672) and the
   MonsterTable says `mode` 0 (skipped) with `awake` false; Rust's stays on
   the floor (y 96) in `mode` 5 (scalar). `sprite_fixed_yaw` -20002 (Python's
   upside-down sprite code) vs -10000 for both monsters. Cause: monster
   gravity (`g_*` columns, `engine/monster_gravity.py`) not ported.
3. **gravity_test, Soma `velocity`** at 600 ticks: one brush body falling up
   differs by 3e-4 (relative 5e-6) in y.
4. **Office_1970s Edit (BigWorld editor streaming)**: Python's editor holds
   5595 things / 4484 brushes, Rust's `streaming::edit_view` 4905 / 3975
   (1150 things and 789 brushes only in Python, 460 / 280 only in Rust):
   the resident sets differ. `model_recipe_id` differs on 3180 of the 4445
   shared rows (intern order follows the resident set).
5. **Office_1970s Play 120**: counts agree (10165 things, 9406 brushes, 822
   bodies). EntityTable `pos` differs on 332 rows (bodies settled 0.0144 to
   14 units apart, e.g. a prop at y 16 in Python, 30.4 in Rust),
   `sprite_key_id` on 239 rows and `model_recipe_id` on 9458 (intern
   order); Soma `position` / `_origin` on 9 bodies (0.0144), `_synced_pos` /
   `_synced_turn` on 9 bodies (NaN in Python: never synced; Rust synced).
