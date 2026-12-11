# Brush model proposal

## Direction

The long-term model should give brush geometry and face material a single
canonical owner. Box brushes and convex brushes currently expose overlapping
representations: bounds, planes, per-face texture dictionaries, and runtime
mover state. The migration must preserve what the renderer draws and what the
editor and physics readers observe while those representations are unified.

## Stage 0: pin current behaviour

Two checked-in fixtures protect the migration:

- `tests/brush_model/semantics_snapshot.json` records each shipped map's
  brush count, encoding inventory, drawn-face/material/bounds digest, and
  known inconsistencies.
- `tests/brush_model/write_sites.json` records where desktop code writes
  the fields targeted by the migration. The static scanner is deliberately
  conservative: writes to a dictionary key such as `pos` count even when the
  dictionary is a Thing record rather than a brush.

Regenerate these fixtures only with
`python tools/brush_semantics_snapshot.py --write`, after reviewing the map
and source changes. Commit the fixtures with the change they describe. Do not
run the generator after tests: tests may create temporary capture maps.

## 3.6.0.0 baseline

The fixtures are regenerated from the 3.6.0.0 shipped-map inventory (35 maps).
This removes two stale `_capture_tmp_*.json` entries that were left in the
previous snapshot and records the current Lift and 1970s Office map geometry.
The `Office_1970s.json` and `Office_Floor.json` digests now pin the current
authored map contents; the Lift test map records its current box/convex brush
inventory. These values are the new baseline, not permission to update the
snapshot when a later change unexpectedly alters a map.

The `dLight2_Test.json` snapshot deliberately records both `original_pos`
and `rotation_yaw` on its rotating mover. The latter preserves its authored
rotation state and is expected; do not remove it from the baseline as drift.

The write-site ratchet also records three `pos` writes in
`editor/main_window.py`. The additional write is in
`MainWindow.save_play_placement`: when a user saves a Thing's position from
Play, it updates that Thing's position in the captured authored-world record.
The scanner counts all dictionary `pos` writes, including Thing records, so
this deliberate runtime-to-authored Thing placement write is included in the
baseline. It is not a new brush-transform write.
