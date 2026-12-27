# Debug Tables: comparing two exports

Debug > Debug Tables exports what the engine's tables hold as a `fio-debug-tables-v1` zip (`fio_sim::debug_tables`): one
file per column, with the ids of the rows. Two such exports, of two builds or of two plays, can be compared table by table
and column by column.

## Running it

```bash
# Headless: Edit, or Play after N ticks of the set input
target/release/fio-app --map maps/gravity_test.json --debug-tables-export a.zip --play-ticks 120 [--select-thing N]
target/release/fio-diff export-tables maps/gravity_test.json b.zip --ticks 120

# Compare (exit 1 on a difference beyond the tolerances)
target/release/fio-diff tables a.zip b.zip [--atol 1e-6] [--rtol 1e-6] [--ignore T/c,...] [-v]
```

`fio-app --frames N --debug-tables-export a.zip` (with a window) exports the app's own state after its last frame instead,
with the renderer's statistics and GPU pools in `pipeline.txt`.

## What the comparison does

* Only the live rows (`memory.json`'s `count`) are compared, so the capacity allocated does not matter.
* Rows are matched by their id (`row_ids.json`: each table's id per live row). A row with no id on one side pairs, in row
  order, with a row left over on the other.
* Floats are equal within `atol + rtol * max(|a|, |b|)` (1e-6 each unless given), NaN equals NaN; integers and booleans
  exactly. Another type with equal values is reported as DTYPE.
* Slot lists (`*_slots`, `*_rows`) are compared whole, in order.
* A table or column only one side has is listed, not failed.

## The tables

| Table | From | Holds |
|---|---|---|
| RenderTable | `fio-sim::brush_table` | each brush's bounds, turn, whether it is hidden |
| EntityTable | `fio-sim::entity_table` | each entity's place, class, sprite or model |
| MonsterTable | `fio-ai::table` | each monster's state; empty in Edit |
| SomaRows | `fio-physics::soma` | each body's state |
| GravityVolumes | `fio-physics::gravity_volumes` | Play only |
| PortalSight | `fio-sim::portals` | the open pairs of portals; Play only |
| TerrainTable | `fio_sim::debug_tables::terrain_table` | one row per chunk the 3D view draws; none in a headless export |

Fio culls on the GPU, so there are no lists of visible brushes and no draw keys (`key_microscope.json` says so). The columns
of the wound sprites and of the lights, portals and effects as drawn are not in the tables.
