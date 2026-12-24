# diff

What the tests compare Fio with. The recordings stay as they are; when a result is meant to change, the test's expectation
is changed instead.

## Contents

- `DEBUG_TABLES.md`: how two Debug Tables exports are compared.
- `cutscenes/`: cutscenes of the maps in `maps/`.
- `debug_tables_parity.json`: which columns of the Debug Tables are known to agree.
- `demo/`: small maps that show a feature.
- `fixtures/`: the recordings, a folder for each subject. Maps that are shipped no more, or were changed after the recordings were
  made, are in its `maps/` and in the pack in its `assets/`.
- `maps/`: maps made for the tests.
- `model_views/`: small maps for looking at how models are drawn.
- `portable_digests.json`: checksums of whole plays, the same on every system.
- `trace_parity.json`: how far each recorded play is known to agree.
